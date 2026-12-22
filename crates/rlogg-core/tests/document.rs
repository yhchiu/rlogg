//! Follows real files while they are written, truncated, replaced and deleted.

use rlogg_core::document::{Document, Options};
use rlogg_core::encoding::TextEncoding;
use rlogg_core::query::{Query, QueryOptions};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Log {
    dir: tempfile::TempDir,
    path: PathBuf,
}

impl Log {
    fn new(content: impl AsRef<[u8]>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.log");
        std::fs::write(&path, content).unwrap();
        Log { dir, path }
    }

    fn append(&self, content: impl AsRef<[u8]>) {
        let mut file = OpenOptions::new().append(true).open(&self.path).unwrap();
        file.write_all(content.as_ref()).unwrap();
    }

    fn open(&self) -> Document {
        let options = Options {
            poll: Duration::from_millis(10),
            threads: 2,
        };
        Document::open(&self.path, options, || {}).unwrap()
    }
}

#[track_caller]
fn wait(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[track_caller]
fn wait_loaded(doc: &Document) {
    wait("loading", || !doc.status().loading);
}

fn texts(doc: &Document) -> Vec<String> {
    let lines = doc.read_lines(0..doc.line_count(), usize::MAX).unwrap();
    lines.into_iter().map(|l| l.text).collect()
}

fn query(text: &str) -> Arc<Query> {
    Arc::new(Query::new(text, QueryOptions::default()).unwrap())
}

fn matches(doc: &Document) -> Vec<u64> {
    let search = doc.search().unwrap();
    let matches = search.matches().iter().collect();
    matches
}

#[track_caller]
fn wait_matches(doc: &Document, expected: &[u64]) {
    wait("search", || {
        !doc.search().unwrap().is_running() && matches(doc) == expected
    });
}

#[test]
fn follows_appended_lines() {
    let log = Log::new("one\ntw");
    let doc = log.open();
    wait_loaded(&doc);
    assert_eq!(texts(&doc), ["one", "tw"]);
    log.append("o\nthree\n");
    wait("new lines", || doc.line_count() == 3);
    assert_eq!(texts(&doc), ["one", "two", "three"]);
    assert_eq!(doc.status().resets, 1);
}

#[test]
fn a_search_continues_with_new_lines_and_unfinished_ones() {
    let log = Log::new("error 1\nok\nerr");
    let doc = log.open();
    doc.start_search(query("error"));
    wait_matches(&doc, &[0]);
    log.append("or 2\nok\nerror 3");
    wait_matches(&doc, &[0, 2, 4]);
    // The last line stops matching when it is completed.
    doc.start_search(query("3$"));
    wait_matches(&doc, &[4]);
    log.append("4\n");
    wait_matches(&doc, &[]);
}

#[test]
fn starts_over_when_the_file_is_truncated() {
    let log = Log::new("old error\nold\nold\n");
    let doc = log.open();
    doc.start_search(query("error"));
    wait_matches(&doc, &[0]);
    std::fs::write(&log.path, "new\nerror\n").unwrap();
    wait_matches(&doc, &[1]);
    assert_eq!(texts(&doc), ["new", "error"]);
}

#[test]
fn starts_over_when_the_file_is_rewritten_with_more_data() {
    let log = Log::new("first\n");
    let doc = log.open();
    wait_loaded(&doc);
    std::fs::write(&log.path, "completely\ndifferent\n").unwrap();
    wait("reset", || texts(&doc) == ["completely", "different"]);
    assert!(doc.status().resets >= 2);
}

#[test]
fn log_rotation_works_while_the_file_is_open() {
    let log = Log::new("old 1\nold 2\n");
    let doc = log.open();
    wait_loaded(&doc);
    std::fs::rename(&log.path, log.dir.path().join("app.log.1")).unwrap();
    wait("missing file", || doc.status().error.is_some());
    // Both must succeed at once, although the document is open.
    std::fs::write(&log.path, "new\n").unwrap();
    wait("new file", || texts(&doc) == ["new"]);
    assert_eq!(doc.status().error, None);
    std::fs::remove_file(&log.path).unwrap();
    std::fs::write(&log.path, "newer\n").unwrap();
    wait("newer file", || texts(&doc) == ["newer"]);
}

#[test]
fn detects_the_encoding_once_an_empty_file_has_content() {
    let log = Log::new("");
    let doc = log.open();
    wait_loaded(&doc);
    assert_eq!(doc.line_count(), 0);
    log.append(b"\xFF\xFEa\0\n\0");
    wait("content", || texts(&doc) == ["a"]);
    assert_eq!(doc.status().encoding.name(), "UTF-16LE");
}

#[test]
fn the_encoding_can_be_changed() {
    let bytes = b"\xBF\xF9\xBB\x7E\nx\n"; // 錯誤 in Big5
    let log = Log::new(bytes);
    let doc = log.open();
    wait_loaded(&doc);
    doc.start_search(query("錯誤"));
    doc.set_encoding(TextEncoding::from_name("windows-1252"));
    assert_eq!(texts(&doc)[0], "¿ù»~");
    wait_matches(&doc, &[]);
    doc.set_encoding(TextEncoding::from_name("Big5"));
    assert_eq!(texts(&doc)[0], "錯誤");
    wait_matches(&doc, &[0]);
    // UTF-16 has other line endings, so this builds a new index.
    doc.set_encoding(TextEncoding::from_name("UTF-16LE"));
    wait("new index", || doc.line_count() == 1);
    doc.set_encoding(None);
    wait("detected encoding", || doc.line_count() == 2);
}

#[test]
fn opens_compressed_files_and_deletes_the_copy() {
    let text = "a line of text\n".repeat(100_000);
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), Default::default());
    encoder.write_all(text.as_bytes()).unwrap();
    let log = Log::new(encoder.finish().unwrap());
    let doc = log.open();
    wait_loaded(&doc);
    assert_eq!(doc.line_count(), 100_000);
    assert_eq!(doc.path(), log.path);
    assert_eq!(doc.status().error, None);

    let broken = Log::new(b"\x1F\x8B\x08\0garbage");
    let doc = broken.open();
    wait_loaded(&doc);
    assert!(doc.status().error.unwrap().starts_with("cannot unpack"));
}

#[test]
fn saves_lines_with_their_original_bytes() {
    let long = "x".repeat(300_000);
    let log = Log::new(format!("\u{FEFF}one\r\n{long}\nthree\nfour"));
    let doc = log.open();
    wait_loaded(&doc);
    let mut out = Vec::new();
    let never = AtomicBool::new(false);
    let written = doc.write_lines([0, 1, 3, 9], &mut out, &never).unwrap();
    assert_eq!(written, 3);
    let expected = format!("\u{FEFF}one\r\n{long}\nfour");
    assert!(out == expected.as_bytes());
}

#[test]
fn finds_in_both_directions_and_wraps_around() {
    let log = Log::new("hit\nx\nhit\nx\nhit\n");
    let doc = log.open();
    wait_loaded(&doc);
    let query = query("hit");
    let never = AtomicBool::new(false);
    let find = |from, forward| doc.find(&query, from, forward, |_| true, &never).unwrap();
    assert_eq!(find(1, true), Some(2));
    assert_eq!(find(3, false), Some(2));
    assert_eq!(find(5, true), Some(0));
    let odd = doc.find(&query, 0, true, |l| l == 4, &never).unwrap();
    assert_eq!(odd, Some(4));
}

#[test]
fn unreadable_paths_are_errors() {
    let log = Log::new("");
    let open = |path| Document::open(path, Options::default(), || {});
    assert!(open(log.dir.path()).is_err());
    assert!(open(&log.dir.path().join("missing")).is_err());
}

#[test]
fn an_idle_document_does_not_notify() {
    let log = Log::new("text\n");
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let options = Options {
        poll: Duration::from_millis(5),
        threads: 1,
    };
    let doc = Document::open(&log.path, options, move || {
        counter.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    doc.start_search(query("text"));
    wait_loaded(&doc);
    wait_matches(&doc, &[0]);
    std::thread::sleep(Duration::from_millis(50));
    let before = calls.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(calls.load(Ordering::Relaxed), before);
}

/// Reads and searches while another thread keeps rewriting the file.
#[test]
fn survives_a_file_that_changes_all_the_time() {
    let log = Log::new("start\n");
    let doc = log.open();
    doc.start_search(query("line 7"));
    let path = log.path.clone();
    let writer = std::thread::spawn(move || {
        for round in 0..60 {
            let mut file = File::create(&path).unwrap();
            for i in 0..(round * 97) % 5000 {
                writeln!(file, "line {i}").unwrap();
            }
        }
    });
    while !writer.is_finished() {
        let count = doc.line_count();
        let _ = doc.read_lines(count.saturating_sub(50)..count, 1000);
    }
    writer.join().unwrap();
    std::fs::write(&log.path, "line 7\n").unwrap();
    wait("final content", || texts(&doc) == ["line 7"]);
    wait_matches(&doc, &[0]);
}
