//! An open log file that is indexed, watched and searched in the background.

use crate::archive;
use crate::encoding::{self, TextEncoding};
use crate::index::LineIndex;
use crate::lines::LineSet;
use crate::priority;
use crate::query::Query;
use crate::reader::{Line, LineReader};
use crate::search::{default_threads, Scope};
use crate::source::{identify, read_at, FileId, FileSource};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant, SystemTime};

const READ_SIZE: usize = 1 << 20;
/// How much of the start and end of the indexed part is compared to notice
/// that a file was rewritten.
const PRINT_SIZE: usize = 1024;
/// While a file is still being loaded, a search waits for this much new data
/// before it continues.
const SEARCH_STEP: u64 = 64 << 20;
/// Shortest time between two progress notifications.
const NOTIFY_INTERVAL: Duration = Duration::from_millis(60);

#[derive(Clone, Debug)]
pub struct Options {
    /// How often the file is checked for changes.
    pub poll: Duration,
    /// Threads used by a search.
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            poll: Duration::from_millis(500),
            threads: default_threads(),
        }
    }
}

/// What a front end needs to know to draw a document.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// Increases when the file was truncated, replaced or rewritten. Line
    /// numbers from before then are meaningless.
    pub resets: u64,
    /// Increases when lines that were already known may read differently.
    pub revision: u64,
    pub line_count: u64,
    pub indexed: u64,
    pub file_size: u64,
    pub encoding: TextEncoding,
    pub modified: Option<SystemTime>,
    /// The existing content has not been indexed completely yet.
    pub loading: bool,
    /// The file could not be read. The last known content is kept.
    pub error: Option<String>,
}

struct State {
    encoding: TextEncoding,
    detected: TextEncoding,
    chosen: Option<TextEncoding>,
    resets: u64,
    revision: u64,
    file_size: u64,
    modified: Option<SystemTime>,
    indexing: bool,
    unpacking: bool,
    read_error: Option<String>,
    unpack_error: Option<String>,
    reload: bool,
    search: Option<Arc<Search>>,
}

type Notify = Box<dyn Fn() + Send + Sync>;

struct Shared {
    /// The file that is read: the log itself, or a temporary unpacked copy.
    source: FileSource,
    index: RwLock<LineIndex>,
    state: Mutex<State>,
    /// Signals changes of `state`, `index` and `stop`, and cancelled searches.
    changed: Condvar,
    stop: AtomicBool,
    notify: Notify,
    options: Options,
}

/// An open log file. Dropping it stops all background work.
pub struct Document {
    shared: Arc<Shared>,
    path: PathBuf,
    /// Unpacked copy of a compressed file, deleted with the document.
    unpacked: Option<tempfile::TempPath>,
}

/// A running or finished search.
pub struct Search {
    query: Arc<Query>,
    matches: RwLock<LineSet>,
    searched: AtomicU64,
    running: AtomicBool,
    cancel: AtomicBool,
    error: Mutex<Option<String>>,
}

impl Search {
    pub fn query(&self) -> &Arc<Query> {
        &self.query
    }

    /// Lines that were found so far. Hold the guard only briefly.
    pub fn matches(&self) -> RwLockReadGuard<'_, LineSet> {
        self.matches.read().unwrap()
    }

    /// Number of bytes searched so far.
    pub fn searched(&self) -> u64 {
        self.searched.load(Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }
}

/// Limits how often a front end is asked to look at new progress.
struct Throttle(Option<Instant>);

impl Throttle {
    fn ready(&mut self) -> bool {
        let now = Instant::now();
        let ready = self.0.is_none_or(|last| now - last >= NOTIFY_INTERVAL);
        if ready {
            self.0 = Some(now);
        }
        ready
    }
}

impl Document {
    /// Opens a log file, or a gzip, bzip2, xz or zstd file with a log in it.
    ///
    /// Returns as soon as the file is known to be readable. `notify` is called
    /// from background threads whenever there is something new to show.
    pub fn open(
        path: &Path,
        options: Options,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        if std::fs::metadata(path)?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                "is a directory",
            ));
        }
        let format = archive::sniff(path)?;
        let (output, unpacked) = match format {
            Some(_) => {
                let file = tempfile::Builder::new().prefix("rlogg-").tempfile()?;
                let (file, path) = file.into_parts();
                (Some(file), Some(path))
            }
            None => (None, None),
        };
        let shared = Arc::new(Shared {
            source: FileSource::new(unpacked.as_deref().unwrap_or(path).to_owned()),
            index: RwLock::new(LineIndex::new(TextEncoding::UTF_8.newline(), 0)),
            state: Mutex::new(State {
                encoding: TextEncoding::UTF_8,
                detected: TextEncoding::UTF_8,
                chosen: None,
                resets: 0,
                revision: 0,
                file_size: 0,
                modified: None,
                indexing: true,
                unpacking: format.is_some(),
                read_error: None,
                unpack_error: None,
                reload: false,
                search: None,
            }),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
            notify: Box::new(notify),
            options,
        });
        if let (Some(format), Some(output)) = (format, output) {
            let (shared, path) = (shared.clone(), path.to_owned());
            spawn("unpack", move || shared.unpack(&path, format, output))?;
        }
        let (watcher, searcher) = (shared.clone(), shared.clone());
        spawn("watch", move || watcher.watch())?;
        spawn("search", move || searcher.search_loop())?;
        Ok(Document {
            shared,
            path: path.to_owned(),
            unpacked,
        })
    }

    /// The path that was opened.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn status(&self) -> Status {
        let state = self.shared.lock();
        let index = self.shared.index.read().unwrap();
        Status {
            resets: state.resets,
            revision: state.revision,
            line_count: index.line_count(),
            indexed: index.size(),
            file_size: state.file_size.max(index.size()),
            encoding: state.encoding,
            modified: state.modified,
            loading: state.loading(),
            error: state.unpack_error.clone().or(state.read_error.clone()),
        }
    }

    pub fn line_count(&self) -> u64 {
        self.shared.index.read().unwrap().line_count()
    }

    /// The encoding that the user chose, if any.
    pub fn chosen_encoding(&self) -> Option<TextEncoding> {
        self.shared.lock().chosen
    }

    /// Uses `encoding` from now on, or the detected one for `None`.
    pub fn set_encoding(&self, encoding: Option<TextEncoding>) {
        let mut state = self.shared.lock();
        state.chosen = encoding;
        let encoding = encoding.unwrap_or(state.detected);
        if encoding == state.encoding {
            return;
        }
        if encoding.newline() == state.encoding.newline() {
            // Lines start at the same places, so the index stays valid.
            state.encoding = encoding;
            state.revision += 1;
            self.shared.restart_search(&mut state);
            drop(state);
            (self.shared.notify)();
        } else {
            state.reload = true;
            self.shared.changed.notify_all();
        }
    }

    /// Indexes the file again from the start.
    pub fn reload(&self) {
        self.shared.lock().reload = true;
        self.shared.changed.notify_all();
    }

    fn reader<'a>(&self, file: &'a File) -> LineReader<'a> {
        let encoding = self.shared.lock().encoding;
        let size = self.shared.index.read().unwrap().size();
        LineReader::new(file, encoding, size)
    }

    /// Reads the given lines. Lines that do not exist are left out, and lines
    /// longer than `cap` bytes are cut.
    pub fn read_lines(
        &self,
        lines: impl IntoIterator<Item = u64>,
        cap: usize,
    ) -> io::Result<Vec<Line>> {
        let file = self.shared.source.open()?;
        let locate = |line| self.shared.index.read().unwrap().locate(line);
        self.reader(&file).read_lines(locate, lines, cap)
    }

    /// Copies the stored bytes of the given lines, in the file's encoding.
    /// Returns the number of lines written.
    pub fn write_lines(
        &self,
        lines: impl IntoIterator<Item = u64>,
        out: &mut impl Write,
        cancel: &AtomicBool,
    ) -> io::Result<u64> {
        let file = self.shared.source.open()?;
        let mut reader = self.reader(&file);
        // Keep the byte order mark, so that the result is read the same way.
        let mark = self.shared.index.read().unwrap().data_start() as usize;
        let mut head = vec![0; mark];
        let n = read_at(&file, &mut head, 0)?;
        out.write_all(&head[..n])?;

        let mut written = 0;
        let mut next = None;
        for line in lines {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let start = match next {
                Some((n, start)) if n == line => start,
                _ => {
                    let place = self.shared.index.read().unwrap().locate(line);
                    let Some(place) = place else { continue };
                    let Some(start) = reader.line_start(place)? else {
                        continue;
                    };
                    start
                }
            };
            next = reader.copy_line(start, out)?.map(|start| (line + 1, start));
            written += 1;
        }
        Ok(written)
    }

    /// Replaces the current search. It continues with new lines as the file
    /// grows, and starts over when the file is reset.
    pub fn start_search(&self, query: Arc<Query>) {
        self.shared.start_search(&mut self.shared.lock(), query);
    }

    pub fn clear_search(&self) {
        self.shared.stop_search(&mut self.shared.lock());
    }

    pub fn search(&self) -> Option<Arc<Search>> {
        self.shared.lock().search.clone()
    }

    /// Finds the closest line after or before `from` that matches `query` and
    /// is accepted by `accept`, and continues at the other end of the file if
    /// there is none. Blocks the calling thread.
    pub fn find(
        &self,
        query: &Query,
        from: u64,
        forward: bool,
        accept: impl Fn(u64) -> bool,
        cancel: &AtomicBool,
    ) -> io::Result<Option<u64>> {
        let encoding = self.shared.lock().encoding;
        let scope = self.shared.scope(encoding);
        let last = self.line_count().saturating_sub(1);
        if let Some(line) = scope.find(query, from, forward, &accept, cancel)? {
            return Ok(Some(line));
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let other_end = if forward { 0 } else { last };
        scope.find(query, other_end, forward, accept, cancel)
    }

    /// Heap memory of the line index in bytes.
    pub fn index_memory(&self) -> usize {
        self.shared.index.read().unwrap().memory()
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.stop_search(&mut self.shared.lock());
        self.shared.changed.notify_all();
        // Background threads notice this soon. Do not wait for them, because
        // they may be blocked by a slow network drive. The unpacked copy can be
        // deleted while they still have it open.
        self.unpacked = None;
    }
}

impl State {
    fn loading(&self) -> bool {
        self.indexing || self.unpacking
    }
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name(name.into()).spawn(|| {
        priority::lower_current_thread();
        run();
    })?;
    Ok(())
}

/// What is remembered about the indexed file to notice changes.
struct Known {
    id: FileId,
    size: u64,
    modified: Option<SystemTime>,
    head: Vec<u8>,
    tail: Vec<u8>,
}

impl Known {
    fn is_unchanged(&self, file: &File, indexed: u64) -> io::Result<bool> {
        let mut buf = vec![0; self.head.len().max(self.tail.len())];
        for (print, offset) in [
            (&self.head, 0),
            (&self.tail, indexed - self.tail.len() as u64),
        ] {
            let n = read_at(file, &mut buf[..print.len()], offset)?;
            if buf[..n] != print[..] {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn remember(&mut self, file: &File, indexed: u64) -> io::Result<()> {
        let len = indexed.min(PRINT_SIZE as u64) as usize;
        for (print, offset) in [(&mut self.head, 0), (&mut self.tail, indexed - len as u64)] {
            print.resize(len, 0);
            let n = read_at(file, print, offset)?;
            print.truncate(n);
        }
        Ok(())
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn unpack(&self, path: &Path, format: archive::Format, mut output: File) {
        let result = archive::decompress(path, format, &mut output, &self.stop);
        let mut state = self.lock();
        state.unpacking = false;
        // The watcher may be waiting, and has to index the rest.
        state.indexing = true;
        state.unpack_error = result.err().map(|e| format!("cannot unpack: {e}"));
        drop(state);
        self.changed.notify_all();
        (self.notify)();
    }

    /// Keeps the index up to date until the document is closed.
    fn watch(&self) {
        let mut known = None;
        let mut throttle = Throttle(None);
        while !self.stopped() {
            // Read before the file, so that data written in between is seen in
            // the next round.
            let unpacking = self.lock().unpacking;
            let result = self.update(&mut known, &mut throttle);
            let mut state = self.lock();
            let error = result.err().map(|e| e.to_string());
            let finished = state.indexing && unpacking == state.unpacking && !state.reload;
            if finished {
                state.indexing = false;
            }
            let news = finished || error != state.read_error;
            state.read_error = error;
            drop(state);
            if news {
                self.changed.notify_all();
                (self.notify)();
            }
            let state = self.lock();
            let poll = if state.unpacking {
                NOTIFY_INTERVAL
            } else {
                self.options.poll
            };
            let idle = |s: &mut State| !self.stopped() && !s.reload && !s.indexing;
            drop(self.changed.wait_timeout_while(state, poll, idle).unwrap());
        }
    }

    /// Indexes what was added to the file, or everything if it was reset.
    fn update(&self, known: &mut Option<Known>, throttle: &mut Throttle) -> io::Result<()> {
        if std::mem::take(&mut self.lock().reload) {
            *known = None;
        }
        let (id, meta) = identify(self.source.path())?;
        let (size, modified) = (meta.len(), meta.modified().ok());
        let mut indexed = self.index.read().unwrap().size();

        let same_file = match known {
            // The encoding of an empty file is unknown, so start over once it
            // has content.
            Some(k) if k.id == id && size >= indexed && (indexed > 0 || size == 0) => {
                if k.size == size && k.modified == modified {
                    return Ok(());
                }
                k.is_unchanged(&*self.source.open()?, indexed)?
            }
            _ => false,
        };
        let file = if same_file {
            self.source.open()?
        } else {
            let file = self.source.reopen()?;
            self.reset(&file, size)?;
            indexed = 0;
            *known = None;
            file
        };
        let known = known.get_or_insert(Known {
            id,
            size: 0,
            modified: None,
            head: Vec::new(),
            tail: Vec::new(),
        });
        {
            let mut state = self.lock();
            state.file_size = size;
            state.modified = modified;
        }

        if size > indexed {
            indexed = self.index_from(&file, indexed, size, throttle)?;
            known.remember(&file, indexed)?;
        }
        // Set last, so that an interrupted update is repeated.
        known.size = size;
        known.modified = modified;
        self.changed.notify_all();
        (self.notify)();
        Ok(())
    }

    fn reset(&self, file: &File, size: u64) -> io::Result<()> {
        let detected = encoding::detect_file(file, size)?;
        let mut state = self.lock();
        let encoding = state.chosen.unwrap_or(detected);
        let mut head = [0; 4];
        let n = read_at(file, &mut head, 0)?;
        let mut index = LineIndex::new(encoding.newline(), encoding.bom_len(&head[..n]) as u64);
        index.reserve_for(size);
        self.stop_running_search(&state);
        *self.index.write().unwrap() = index;
        state.detected = detected;
        state.encoding = encoding;
        state.resets += 1;
        state.revision += 1;
        state.indexing = true;
        self.restart_search(&mut state);
        Ok(())
    }

    /// Reads up to `size` and returns the new indexed size.
    fn index_from(
        &self,
        file: &File,
        mut indexed: u64,
        size: u64,
        throttle: &mut Throttle,
    ) -> io::Result<u64> {
        let unit = self.index.read().unwrap().newline().unit();
        let mut buf = vec![0; READ_SIZE.min((size - indexed) as usize)];
        while indexed < size && !self.stopped() && !self.lock().reload {
            let want = buf.len().min((size - indexed) as usize);
            let n = read_at(file, &mut buf[..want], indexed)? / unit * unit;
            if n == 0 {
                break;
            }
            self.index.write().unwrap().append(&buf[..n]);
            indexed += n as u64;
            if throttle.ready() {
                self.changed.notify_all();
                (self.notify)();
            }
        }
        Ok(indexed)
    }

    fn scope(&self, encoding: TextEncoding) -> Scope<'_> {
        Scope {
            source: &self.source,
            encoding,
            index: &self.index,
            size: self.index.read().unwrap().size(),
        }
    }

    fn stop_running_search(&self, state: &State) {
        if let Some(search) = &state.search {
            search.cancel.store(true, Ordering::Relaxed);
            self.changed.notify_all();
        }
    }

    fn stop_search(&self, state: &mut State) {
        self.stop_running_search(state);
        state.search = None;
    }

    fn restart_search(&self, state: &mut State) {
        if let Some(old) = &state.search {
            let query = old.query.clone();
            self.start_search(state, query);
        }
    }

    fn start_search(&self, state: &mut State, query: Arc<Query>) {
        self.stop_running_search(state);
        state.search = Some(Arc::new(Search {
            query,
            matches: RwLock::new(LineSet::new()),
            searched: AtomicU64::new(0),
            running: AtomicBool::new(true),
            cancel: AtomicBool::new(false),
            error: Mutex::new(None),
        }));
        self.changed.notify_all();
    }

    /// Runs the current search over everything that is indexed, then waits for
    /// more data or another search.
    fn search_loop(&self) {
        let mut current: Option<Arc<Search>> = None;
        // Lines before this one are done. The last line is searched again if
        // it had no line ending yet.
        let mut next_line = 0;
        let mut searched = 0;
        while let Some((search, encoding, loading)) = self.wait_for_search(&current, searched) {
            if !current.as_ref().is_some_and(|c| Arc::ptr_eq(c, &search)) {
                current = Some(search.clone());
                next_line = 0;
                searched = 0;
            }
            let (size, done_lines) = {
                let index = self.index.read().unwrap();
                let partial = u64::from(index.has_partial_line());
                (index.size(), index.line_count() - partial)
            };
            if size > searched {
                search.matches.write().unwrap().truncate(next_line);
                let scope = Scope {
                    size,
                    ..self.scope(encoding)
                };
                let mut throttle = Throttle(None);
                let publish = |found: crate::search::BlockMatches| {
                    if !found.lines.is_empty() {
                        let lines = found.lines.iter().map(|i| found.first_line + i as u64);
                        let lines = lines.filter(|&l| l >= next_line);
                        search.matches.write().unwrap().append(lines);
                    }
                    search.searched.store(found.searched, Ordering::Relaxed);
                    if throttle.ready() {
                        (self.notify)();
                    }
                };
                let threads = self.options.threads;
                let result =
                    scope.search(&search.query, next_line, threads, &search.cancel, publish);
                *search.error.lock().unwrap() = result.err().map(|e| e.to_string());
                searched = size;
                next_line = done_lines;
            }
            if !loading && !search.cancel.load(Ordering::Relaxed) {
                search.running.store(false, Ordering::Relaxed);
            }
            (self.notify)();
        }
    }

    /// Waits until the current search has something to do. Returns `None` when
    /// the document is closed.
    fn wait_for_search(
        &self,
        current: &Option<Arc<Search>>,
        searched: u64,
    ) -> Option<(Arc<Search>, TextEncoding, bool)> {
        let mut state = self.lock();
        loop {
            if self.stopped() {
                return None;
            }
            if let Some(search) = &state.search {
                let loading = state.loading();
                let is_new = !current.as_ref().is_some_and(|c| Arc::ptr_eq(c, search));
                let size = self.index.read().unwrap().size();
                let has_work = if loading {
                    // Starting the threads for every small step would be wasteful.
                    size >= SEARCH_STEP + if is_new { 0 } else { searched }
                } else {
                    is_new || size > searched || search.is_running()
                };
                if has_work {
                    return Some((search.clone(), state.encoding, loading));
                }
            }
            state = self.changed.wait(state).unwrap();
        }
    }
}
