//! Parallel search over blocks of a file.

use crate::encoding::TextEncoding;
use crate::index::{LineIndex, CHUNK};
use crate::lines::BitSet;
use crate::priority;
use crate::query::Query;
use crate::source::{read_at, FileSource};
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

const CHUNKS_PER_BLOCK: u64 = 16;
const BLOCK: u64 = CHUNKS_PER_BLOCK * CHUNK;

/// Longer lines are searched only up to this length, which bounds the memory
/// that each search thread uses.
pub const MAX_LINE: usize = 16 << 20;

/// Half of the processors, but at most four, so that a search on a busy server
/// leaves room for other work.
pub fn default_threads() -> usize {
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    (cpus / 2).clamp(1, 4)
}

/// The part of a file to search.
pub struct Scope<'a> {
    pub source: &'a FileSource,
    pub encoding: TextEncoding,
    pub index: &'a RwLock<LineIndex>,
    /// Indexed size at the start of the search. Later bytes are ignored.
    pub size: u64,
}

/// Matches of one block. Blocks are published in file order.
pub struct BlockMatches {
    /// Number of the first line that starts in the block.
    pub first_line: u64,
    /// Matching lines, relative to `first_line`.
    pub lines: BitSet,
    /// Everything before this offset has been searched.
    pub searched: u64,
}

impl Scope<'_> {
    fn blocks(&self) -> u64 {
        self.size.div_ceil(BLOCK)
    }

    fn block_of(&self, line: u64) -> u64 {
        self.index.read().unwrap().chunk_of(line) / CHUNKS_PER_BLOCK
    }

    /// Searches all lines that start in block `number`. Returns `None` if the
    /// index was rebuilt in the meantime.
    fn search_block(
        &self,
        number: u64,
        query: &Query,
        file: &File,
        buf: &mut Vec<u8>,
    ) -> io::Result<Option<BlockMatches>> {
        let (newline, data_start, newlines) = {
            let index = self.index.read().unwrap();
            let Some(n) = index.newlines_before_chunk(number * CHUNKS_PER_BLOCK) else {
                return Ok(None);
            };
            (index.newline(), index.data_start(), n)
        };
        let unit = newline.unit() as u64;
        let start = number * BLOCK;
        let end = (start + BLOCK).min(self.size);
        // Also read the unit before the block, to see whether a line starts at
        // its first byte.
        let from = if start == 0 { data_start } else { start - unit };
        buf.resize(end.saturating_sub(from) as usize, 0);
        let n = read_at(file, buf, from)?;
        buf.truncate(n);

        let (skip, first_line) = if start == 0 {
            (0, 0)
        } else if newline.ends_with(&buf[..buf.len().min(unit as usize)]) {
            (unit as usize, newlines)
        } else {
            match newline.find_end(buf) {
                Some(end) => (end, newlines + 1),
                // One long line covers the whole block.
                None => (buf.len(), newlines + 1),
            }
        };

        // Complete the last line, unless no line starts in this block at all.
        if skip < buf.len() {
            let mut offset = from + buf.len() as u64;
            while !newline.ends_with(buf) && offset < self.size && buf.len() - skip < MAX_LINE {
                let have = buf.len();
                let more = CHUNK.min(self.size - offset) as usize;
                buf.resize(have + more, 0);
                let n = read_at(file, &mut buf[have..], offset)?;
                buf.truncate(have + n);
                if n == 0 {
                    break;
                }
                offset += n as u64;
                if let Some(end) = newline.find_end(&buf[have..]) {
                    buf.truncate(have + end);
                }
            }
        }

        let text = &buf[skip..];
        let lines = if self.encoding.is_utf8() {
            query.matching_lines(text)
        } else {
            query.matching_lines(self.encoding.decode(text).as_bytes())
        };
        Ok(Some(BlockMatches {
            first_line,
            lines,
            searched: end,
        }))
    }

    /// Searches every line from `from_line` on and passes the matches to
    /// `publish`, block by block in file order. Lines before `from_line` may be
    /// included when they share its block.
    pub fn search(
        &self,
        query: &Query,
        from_line: u64,
        threads: usize,
        cancel: &AtomicBool,
        publish: impl FnMut(BlockMatches) + Send,
    ) -> io::Result<()> {
        struct Ordered<F> {
            next: u64,
            waiting: BTreeMap<u64, BlockMatches>,
            publish: F,
            result: io::Result<()>,
        }
        let first = self.block_of(from_line);
        let blocks = self.blocks();
        let next_block = AtomicU64::new(first);
        let failed = AtomicBool::new(false);
        let ordered = Mutex::new(Ordered {
            next: first,
            waiting: BTreeMap::new(),
            publish,
            result: Ok(()),
        });
        let worker = || {
            priority::lower_current_thread();
            let mut buf = Vec::new();
            let mut file = None;
            loop {
                let number = next_block.fetch_add(1, Ordering::Relaxed);
                if number >= blocks
                    || cancel.load(Ordering::Relaxed)
                    || failed.load(Ordering::Relaxed)
                {
                    return Ok(());
                }
                if file.is_none() {
                    file = Some(self.source.open()?);
                }
                let file = file.as_ref().unwrap();
                let Some(matches) = self.search_block(number, query, file, &mut buf)? else {
                    return Ok(());
                };
                let mut guard = ordered.lock().unwrap();
                let ordered = &mut *guard;
                ordered.waiting.insert(number, matches);
                while let Some(matches) = ordered.waiting.remove(&ordered.next) {
                    ordered.next += 1;
                    (ordered.publish)(matches);
                }
            }
        };
        let threads = threads.clamp(1, (blocks - first.min(blocks)).max(1) as usize);
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    if let Err(e) = worker() {
                        failed.store(true, Ordering::Relaxed);
                        ordered.lock().unwrap().result = Err(e);
                    }
                });
            }
        });
        ordered.into_inner().unwrap().result
    }

    /// Finds the closest matching line at or after `from` (or at or before it)
    /// that `accept` allows. Runs on the calling thread.
    pub fn find(
        &self,
        query: &Query,
        from: u64,
        forward: bool,
        accept: impl Fn(u64) -> bool,
        cancel: &AtomicBool,
    ) -> io::Result<Option<u64>> {
        let file = self.source.open()?;
        let mut buf = Vec::new();
        let start = self.block_of(from);
        let mut number = start;
        while number < self.blocks() && !cancel.load(Ordering::Relaxed) {
            let Some(found) = self.search_block(number, query, &file, &mut buf)? else {
                break;
            };
            let mut lines = found
                .lines
                .iter()
                .map(|i| found.first_line + i as u64)
                .filter(|&l| if forward { l >= from } else { l <= from } && accept(l));
            let hit = if forward { lines.next() } else { lines.last() };
            if hit.is_some() {
                return Ok(hit);
            }
            number = match (forward, number) {
                (true, n) => n + 1,
                (false, 0) => break,
                (false, n) => n - 1,
            };
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::QueryOptions;
    use proptest::prelude::*;

    struct Fixture {
        _dir: tempfile::TempDir,
        source: FileSource,
        index: RwLock<LineIndex>,
        encoding: TextEncoding,
    }

    impl Fixture {
        fn new(data: &[u8], encoding: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("log");
            std::fs::write(&path, data).unwrap();
            let encoding = TextEncoding::from_name(encoding).unwrap();
            let mut index = LineIndex::new(encoding.newline(), encoding.bom_len(data) as u64);
            index.append(data);
            Fixture {
                _dir: dir,
                source: FileSource::new(path),
                index: RwLock::new(index),
                encoding,
            }
        }

        fn scope(&self) -> Scope<'_> {
            Scope {
                source: &self.source,
                encoding: self.encoding,
                index: &self.index,
                size: self.index.read().unwrap().size(),
            }
        }

        fn search(&self, query: &Query, from: u64, threads: usize) -> Vec<u64> {
            let mut found = Vec::new();
            self.scope()
                .search(query, from, threads, &AtomicBool::new(false), |m| {
                    found.extend(m.lines.iter().map(|i| m.first_line + i as u64))
                })
                .unwrap();
            found
        }

        fn find(&self, query: &Query, from: u64, forward: bool) -> Option<u64> {
            self.scope()
                .find(query, from, forward, |_| true, &AtomicBool::new(false))
                .unwrap()
        }
    }

    fn query(text: &str) -> Query {
        Query::new(text, QueryOptions::default()).unwrap()
    }

    #[test]
    fn non_ascii_text_in_legacy_encodings() {
        // The second byte of 功 in Big5 is a backslash, which must not match.
        let text = "成功\nC:\\temp\n許功蓋\n錯誤\n";
        let (data, _, _) = encoding_rs::BIG5.encode(text);
        let f = Fixture::new(&data, "Big5");
        assert_eq!(f.search(&query("功"), 0, 1), [0, 2]);
        assert_eq!(f.search(&query(r"\\"), 0, 1), [1]);
    }

    #[test]
    fn a_line_longer_than_a_block_is_found_once() {
        let mut data = b"first\n".to_vec();
        data.resize(3 * BLOCK as usize, b'x');
        data.extend_from_slice(b"needle\nneedle\n");
        let f = Fixture::new(&data, "UTF-8");
        assert_eq!(f.search(&query("needle"), 0, 3), [1, 2]);
        assert_eq!(f.search(&query("^x"), 0, 3), [1]);
        assert_eq!(f.find(&query("needle"), 0, true), Some(1));
        assert_eq!(f.find(&query("needle"), 1, false), Some(1));
        assert_eq!(f.find(&query("needle"), 0, false), None);
    }

    #[test]
    fn a_missing_file_is_an_error() {
        let f = Fixture::new(b"a\n", "UTF-8");
        std::fs::remove_file(f.source.path()).unwrap();
        let result = f
            .scope()
            .search(&query("a"), 0, 2, &AtomicBool::new(false), |_| {});
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_cancelled_search_publishes_nothing() {
        let f = Fixture::new(b"a\n", "UTF-8");
        let publish = |_| panic!("cancelled");
        f.scope()
            .search(&query("a"), 0, 2, &AtomicBool::new(true), publish)
            .unwrap();
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn matches_a_line_by_line_scan(
            seeds in proptest::collection::vec((0..5u8, 0..200usize), 40..60),
            repeat in 100..400usize,
            wide in any::<bool>(),
        ) {
            // A few blocks of text, with matches of very different density.
            let mut text = String::new();
            for i in 0..repeat {
                for &(kind, len) in &seeds {
                    match kind {
                        0 => text.push_str("ERROR"),
                        1 if i % 50 == 0 => text.push_str("rare 錯誤"),
                        2 => text.push('\r'),
                        _ => {}
                    }
                    text.extend(std::iter::repeat_n('.', len));
                    text.push('\n');
                }
            }
            let (data, encoding) = if wide {
                (text.encode_utf16().flat_map(u16::to_be_bytes).collect(), "UTF-16BE")
            } else {
                (text.clone().into_bytes(), "UTF-8")
            };
            let f = Fixture::new(&data, encoding);
            for pattern in ["error", "錯誤$", "rare", r"^\.{100,}$"] {
                let query = query(pattern);
                let expected: Vec<u64> = text
                    .lines()
                    .enumerate()
                    .filter(|(_, line)| query.is_match(line))
                    .map(|(i, _)| i as u64)
                    .collect();
                prop_assert_eq!(&f.search(&query, 0, 3), &expected);

                let middle = text.lines().count() as u64 / 2;
                let after = expected.iter().copied().find(|&l| l >= middle);
                prop_assert_eq!(f.find(&query, middle, true), after);
                let before = expected.iter().copied().rfind(|&l| l <= middle);
                prop_assert_eq!(f.find(&query, middle, false), before);
            }
        }
    }
}
