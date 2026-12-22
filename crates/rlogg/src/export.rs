//! Copies lines out of a document.

use rlogg_core::document::Document;
use rlogg_core::lines::LineSet;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// Lines to copy.
pub enum Lines {
    Range(Range<u64>),
    Set(LineSet),
}

impl Lines {
    pub fn len(&self) -> u64 {
        match self {
            Lines::Range(range) => range.end - range.start,
            Lines::Set(set) => set.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self) -> Box<dyn Iterator<Item = u64> + '_> {
        match self {
            Lines::Range(range) => Box::new(range.clone()),
            Lines::Set(set) => Box::new(set.iter()),
        }
    }
}

/// Writes the lines to a new file, in the encoding of the document.
pub fn save(doc: &Document, lines: Lines, path: &Path) -> io::Result<u64> {
    // Creating the output would empty the log that is being read.
    if path.exists() && doc.path().canonicalize()? == path.canonicalize()? {
        let message = "a log cannot be replaced with a part of itself";
        return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
    }
    let mut out = BufWriter::with_capacity(1 << 20, File::create(path)?);
    let written = doc.write_lines(lines.iter(), &mut out, &AtomicBool::new(false))?;
    out.flush()?;
    Ok(written)
}

/// Returns the lines as text, or `None` if they take more than `limit` bytes.
pub fn to_text(doc: &Document, lines: Lines, limit: usize) -> io::Result<Option<String>> {
    // Read in small steps, so that a huge selection is noticed early.
    const STEP: usize = 1000;
    let mut text = String::new();
    let mut lines = lines.iter().peekable();
    while lines.peek().is_some() {
        let step: Vec<u64> = lines.by_ref().take(STEP).collect();
        for line in doc.read_lines(step, limit + 1)? {
            if text.len() + line.text.len() + 1 > limit {
                return Ok(None);
            }
            text.push_str(&line.text);
            text.push('\n');
        }
    }
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rlogg_core::document::Options;

    fn open(path: &Path) -> Document {
        let doc = Document::open(path, Options::default(), || {}).unwrap();
        while doc.status().loading {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        doc
    }

    #[test]
    fn saves_and_copies_lines() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let text: String = (0..2500).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&log, &text).unwrap();
        let doc = open(&log);
        assert_eq!(
            to_text(&doc, Lines::Range(0..2500), 1 << 20).unwrap(),
            Some(text)
        );
        assert_eq!(to_text(&doc, Lines::Range(0..2500), 1000).unwrap(), None);

        let out = dir.path().join("out");
        let set = || Lines::Set([3, 2000].into_iter().collect());
        assert_eq!(save(&doc, set(), &out).unwrap(), 2);
        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            "line 3\nline 2000\n"
        );
    }

    #[test]
    fn the_log_itself_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        std::fs::write(&log, "text\n").unwrap();
        let doc = open(&log);
        let other_name = dir.path().join(".").join("log");
        assert!(save(&doc, Lines::Range(0..1), &other_name).is_err());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "text\n");
    }
}
