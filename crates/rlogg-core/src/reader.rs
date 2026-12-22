//! Reads single lines through a small buffer.

use crate::encoding::TextEncoding;
use crate::index::Newline;
use crate::source::read_at;
use std::fs::File;
use std::io;
use std::ops::Range;

const READ_SIZE: usize = 64 * 1024;

/// A decoded line without its line ending.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub number: u64,
    pub text: String,
    /// The line is longer than the requested limit and was cut.
    pub truncated: bool,
}

/// The stored bytes of a line.
pub struct RawLine<'a> {
    /// Content without the line ending.
    pub content: &'a [u8],
    /// Content with the line ending, as far as it was read.
    pub with_ending: &'a [u8],
    /// Where the next line starts, unless this line was cut or is the last one.
    pub next: Option<u64>,
    pub truncated: bool,
}

pub struct LineReader<'a> {
    file: &'a File,
    encoding: TextEncoding,
    newline: Newline,
    /// Bytes after this offset are not indexed yet and are never returned.
    limit: u64,
    buf: Vec<u8>,
    buf_start: u64,
}

impl<'a> LineReader<'a> {
    pub fn new(file: &'a File, encoding: TextEncoding, limit: u64) -> Self {
        LineReader {
            file,
            encoding,
            newline: encoding.newline(),
            limit,
            buf: Vec::new(),
            buf_start: 0,
        }
    }

    fn buf_end(&self) -> u64 {
        self.buf_start + self.buf.len() as u64
    }

    /// Makes the buffer start at or before `offset` and hold at least one byte
    /// after `end`, if the file has one. Keeps bytes that are already loaded.
    fn load(&mut self, offset: u64, end: u64) -> io::Result<()> {
        if offset < self.buf_start || offset > self.buf_end() {
            self.buf.clear();
            self.buf_start = offset;
        }
        if end < self.buf_end() {
            return Ok(());
        }
        let consumed = (offset - self.buf_start) as usize;
        self.buf.drain(..consumed);
        self.buf_start = offset;

        // Read at least as much as we have, so that long lines take few reads.
        let have = self.buf.len();
        let room = self.limit.saturating_sub(self.buf_end());
        let want = (end - self.buf_end()).max(have.max(READ_SIZE) as u64);
        self.buf.resize(have + want.min(room) as usize, 0);
        let n = read_at(
            self.file,
            &mut self.buf[have..],
            self.buf_start + have as u64,
        )?;
        self.buf.truncate(have + n);
        Ok(())
    }

    /// Finds the start of a line from the result of `LineIndex::locate`.
    /// Returns `None` if the file no longer matches the index.
    pub fn line_start(&mut self, (span, skip): (Range<u64>, u64)) -> io::Result<Option<u64>> {
        if skip == 0 {
            return Ok(Some(span.start));
        }
        self.load(span.start, span.end - 1)?;
        let from = (span.start - self.buf_start) as usize;
        let to = self.buf.len().min(from + (span.end - span.start) as usize);
        let end = self.newline.find_nth_end(&self.buf[from..to], skip);
        Ok(end.map(|end| span.start + end as u64))
    }

    /// Reads the line that starts at `start`, but at most about `cap` bytes.
    pub fn raw_line(&mut self, start: u64, cap: usize) -> io::Result<RawLine<'_>> {
        let unit = self.newline.unit();
        let mut scanned = 0;
        let end = loop {
            self.load(start, start + scanned as u64)?;
            let from = (start - self.buf_start) as usize;
            let line = &self.buf[from..];
            if let Some(end) = self.newline.find_end(&line[scanned..]) {
                break Some(scanned + end);
            }
            let loaded = line.len() / unit * unit;
            if loaded == scanned || loaded >= cap {
                scanned = loaded;
                break None;
            }
            scanned = loaded;
        };
        let line = &self.buf[(start - self.buf_start) as usize..];
        let full = end.unwrap_or(scanned);
        let mut content = &line[..full];
        if end.is_some() {
            content = &content[..full - unit];
            let cr: &[u8] = match self.newline {
                Newline::Byte => b"\r",
                Newline::Utf16Le => b"\r\0",
                Newline::Utf16Be => b"\0\r",
            };
            content = content.strip_suffix(cr).unwrap_or(content);
        }
        let cut = content.len() > cap;
        if cut {
            content = &content[..cap / unit * unit];
        }
        Ok(RawLine {
            content,
            with_ending: &line[..full],
            next: end.map(|end| start + end as u64),
            truncated: cut || (end.is_none() && start + (scanned as u64) < self.limit),
        })
    }

    /// Copies the line that starts at `offset` with its line ending, whatever
    /// its length. Returns the start of the next line, if there is one.
    pub fn copy_line(
        &mut self,
        mut offset: u64,
        out: &mut impl io::Write,
    ) -> io::Result<Option<u64>> {
        loop {
            self.load(offset, offset)?;
            let data = &self.buf[(offset - self.buf_start) as usize..];
            if let Some(end) = self.newline.find_end(data) {
                out.write_all(&data[..end])?;
                return Ok(Some(offset + end as u64));
            }
            let whole = data.len() / self.newline.unit() * self.newline.unit();
            if whole == 0 {
                return Ok(None);
            }
            out.write_all(&data[..whole])?;
            offset += whole as u64;
        }
    }

    /// Reads and decodes lines, given in any order. Lines that cannot be found
    /// are left out. `cap` limits the length of each line in bytes.
    pub fn read_lines(
        &mut self,
        locate: impl Fn(u64) -> Option<(Range<u64>, u64)>,
        lines: impl IntoIterator<Item = u64>,
        cap: usize,
    ) -> io::Result<Vec<Line>> {
        let mut result = Vec::new();
        // Where the line after the previous one starts.
        let mut next: Option<(u64, u64)> = None;
        for number in lines {
            let start = match next {
                Some((n, start)) if n == number => start,
                _ => {
                    let Some(place) = locate(number) else {
                        continue;
                    };
                    match self.line_start(place)? {
                        Some(start) => start,
                        None => continue,
                    }
                }
            };
            let (encoding, limit) = (self.encoding, self.limit);
            let raw = self.raw_line(start, cap)?;
            let mut text = encoding.decode(raw.content).into_owned();
            if raw.truncated && text.ends_with('\u{FFFD}') {
                // The cut may have split the last character.
                text.pop();
            }
            // The limit ends the last line, so there is nothing after it.
            next = raw.next.filter(|&n| n < limit).map(|n| (number + 1, n));
            let truncated = raw.truncated;
            result.push(Line {
                number,
                text,
                truncated,
            });
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{LineIndex, CHUNK};
    use proptest::prelude::*;
    use std::io::Write;

    struct Fixture {
        file: File,
        index: LineIndex,
        encoding: TextEncoding,
    }

    fn fixture(data: &[u8], encoding: &str) -> Fixture {
        let encoding = TextEncoding::from_name(encoding).unwrap();
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(data).unwrap();
        let mut index = LineIndex::new(encoding.newline(), encoding.bom_len(data) as u64);
        index.append(data);
        Fixture {
            file,
            index,
            encoding,
        }
    }

    impl Fixture {
        fn read(&self, lines: impl IntoIterator<Item = u64>, cap: usize) -> Vec<Line> {
            LineReader::new(&self.file, self.encoding, self.index.size())
                .read_lines(|n| self.index.locate(n), lines, cap)
                .unwrap()
        }

        fn texts(&self, lines: impl IntoIterator<Item = u64>) -> Vec<String> {
            let lines = self.read(lines, usize::MAX);
            lines.into_iter().map(|l| l.text).collect()
        }
    }

    #[test]
    fn strips_line_endings() {
        let f = fixture(b"one\r\n\r\ntwo\nthree\r", "UTF-8");
        assert_eq!(f.texts(0..9), ["one", "", "two", "three\r"]);
    }

    #[test]
    fn skips_the_byte_order_mark() {
        let f = fixture(b"\xEF\xBB\xBFone\ntwo", "UTF-8");
        assert_eq!(f.texts(0..2), ["one", "two"]);
        let f = fixture(b"\xFE\xFF\0a\0\r\0\n\0b", "UTF-16BE");
        assert_eq!(f.texts(0..2), ["a", "b"]);
    }

    #[test]
    fn cuts_long_lines_between_characters() {
        let long = "字".repeat(100_000);
        let f = fixture(format!("{long}\nnext\n").as_bytes(), "UTF-8");
        let lines = f.read(0..2, 1000);
        assert_eq!(lines[0].text, "字".repeat(333));
        assert!(lines[0].truncated);
        assert_eq!(
            (lines[1].text.as_str(), lines[1].truncated),
            ("next", false)
        );
        assert_eq!(f.texts(0..1), [long]);
    }

    #[test]
    fn a_line_longer_than_many_chunks_does_not_hide_the_next_one() {
        let mut data = vec![b'x'; 5 * CHUNK as usize + 7];
        data.extend_from_slice(b"\nend");
        let f = fixture(&data, "UTF-8");
        assert_eq!(f.texts([1]), ["end"]);
        assert_eq!(f.texts([0])[0].len(), 5 * CHUNK as usize + 7);
    }

    #[test]
    fn a_shrunken_file_gives_fewer_lines_instead_of_an_error() {
        let f = fixture(&b"line\n".repeat(50_000), "UTF-8");
        f.file.set_len(100).unwrap();
        assert!(f.texts([40_000]).is_empty());
    }

    /// Lines of very different lengths, so that they fall on, before and after
    /// chunk boundaries.
    fn any_lines() -> impl Strategy<Value = Vec<String>> {
        let line = prop_oneof![
            4 => "[a-z字é\r]{0,12}",
            2 => (0..3000usize).prop_map(|n| "y".repeat(n)),
            1 => (65_000..66_100usize).prop_map(|n| "z".repeat(n)),
        ];
        proptest::collection::vec(line, 1..60)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn matches_a_naive_split(lines in any_lines(), end in any::<bool>(), wide in any::<bool>()) {
            let mut text = lines.join("\n");
            if end {
                text.push('\n');
            }
            let (data, encoding) = if wide {
                (text.encode_utf16().flat_map(u16::to_le_bytes).collect(), "UTF-16LE")
            } else {
                (text.clone().into_bytes(), "UTF-8")
            };
            let f = fixture(&data, encoding);
            // `lines` treats "\r\n" and a missing final newline the way we do.
            let expected: Vec<&str> = text.lines().collect();
            prop_assert_eq!(f.index.line_count(), expected.len() as u64);
            prop_assert_eq!(&f.texts(0..expected.len() as u64), &expected);
            let backwards: Vec<_> = expected.iter().rev().copied().collect();
            prop_assert_eq!(f.texts((0..expected.len() as u64).rev()), backwards);
        }
    }
}
