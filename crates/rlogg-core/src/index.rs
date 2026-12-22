//! Sparse line index: the number of newlines before each 64 KiB chunk.

use std::ops::Range;

/// Size of the span covered by one index entry.
pub const CHUNK: u64 = 64 * 1024;

/// How a line feed is stored in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Newline {
    Byte,
    Utf16Le,
    Utf16Be,
}

impl Newline {
    /// Size of one code unit in bytes.
    pub fn unit(self) -> usize {
        match self {
            Newline::Byte => 1,
            Newline::Utf16Le | Newline::Utf16Be => 2,
        }
    }

    fn bytes(self) -> [u8; 2] {
        match self {
            Newline::Byte | Newline::Utf16Le => [b'\n', 0],
            Newline::Utf16Be => [0, b'\n'],
        }
    }

    /// Counts line feeds. For UTF-16, `data` must start on a code unit.
    pub fn count(self, data: &[u8]) -> u64 {
        match self {
            Newline::Byte => memchr::memchr_iter(b'\n', data).count() as u64,
            _ => {
                let nl = u16::from_ne_bytes(self.bytes());
                // Summing short runs into a u16 lets the compiler vectorize the loop.
                data.chunks(2 * 4096)
                    .map(|run| {
                        run.chunks_exact(2)
                            .map(|u| u16::from(u16::from_ne_bytes([u[0], u[1]]) == nl))
                            .sum::<u16>() as u64
                    })
                    .sum()
            }
        }
    }

    /// Returns the offset just after the first line feed.
    pub fn find_end(self, data: &[u8]) -> Option<usize> {
        match self {
            Newline::Byte => memchr::memchr(b'\n', data).map(|i| i + 1),
            _ => {
                let nl = self.bytes();
                let mut from = 0;
                // Look for the low byte, then check that it lies in the right half of a unit.
                loop {
                    let at = from + memchr::memchr(b'\n', &data[from..])?;
                    let unit = at & !1;
                    if data.get(unit..unit + 2) == Some(&nl[..]) {
                        return Some(unit + 2);
                    }
                    from = at + 1;
                }
            }
        }
    }

    /// Returns the offset just after the `n`th line feed, counting from 1.
    pub fn find_nth_end(self, data: &[u8], n: u64) -> Option<usize> {
        let mut at = 0;
        for _ in 0..n {
            at += self.find_end(&data[at..])?;
        }
        Some(at)
    }

    pub fn ends_with(self, data: &[u8]) -> bool {
        data.ends_with(&self.bytes()[..self.unit()])
    }
}

/// Maps line numbers to chunks of the file.
#[derive(Clone, Debug)]
pub struct LineIndex {
    newline: Newline,
    /// Length of the byte order mark. The first line starts after it.
    data_start: u64,
    /// `before[i]` is the number of newlines in the first `i * CHUNK` bytes.
    before: Vec<u64>,
    size: u64,
    newlines: u64,
    ends_with_newline: bool,
}

impl LineIndex {
    pub fn new(newline: Newline, data_start: u64) -> Self {
        LineIndex {
            newline,
            data_start,
            before: vec![0],
            size: 0,
            newlines: 0,
            ends_with_newline: false,
        }
    }

    /// Avoids spare capacity from repeated growth when the file size is known.
    pub fn reserve_for(&mut self, file_size: u64) {
        let entries = (file_size / CHUNK) as usize + 1;
        self.before
            .reserve_exact(entries.saturating_sub(self.before.len()));
    }

    /// Adds the bytes that follow the indexed part of the file.
    ///
    /// For UTF-16 the length must be even.
    pub fn append(&mut self, mut data: &[u8]) {
        debug_assert_eq!(data.len() % self.newline.unit(), 0);
        if data.is_empty() {
            return;
        }
        self.ends_with_newline = self.newline.ends_with(data);
        while !data.is_empty() {
            let room = (CHUNK - self.size % CHUNK) as usize;
            let (head, rest) = data.split_at(room.min(data.len()));
            self.newlines += self.newline.count(head);
            self.size += head.len() as u64;
            if self.size.is_multiple_of(CHUNK) {
                self.before.push(self.newlines);
            }
            data = rest;
        }
    }

    pub fn newline(&self) -> Newline {
        self.newline
    }

    pub fn data_start(&self) -> u64 {
        self.data_start
    }

    /// Number of bytes indexed so far.
    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn line_count(&self) -> u64 {
        self.newlines + u64::from(self.has_partial_line())
    }

    /// Whether the last line has no newline yet, so it may still grow.
    pub fn has_partial_line(&self) -> bool {
        self.size > self.data_start && !self.ends_with_newline
    }

    /// Number of newlines before chunk `chunk`, if it is indexed.
    pub fn newlines_before_chunk(&self, chunk: u64) -> Option<u64> {
        self.before.get(chunk as usize).copied()
    }

    /// Finds where `line` starts: the bytes to scan, and how many newlines to
    /// skip in them. Returns `None` if the line does not exist.
    pub fn locate(&self, line: u64) -> Option<(Range<u64>, u64)> {
        if line >= self.line_count() {
            return None;
        }
        if line == 0 {
            return Some((self.data_start..self.data_start, 0));
        }
        // The line starts after newline number `line`, which lies in the last
        // chunk with fewer newlines than that before it.
        let chunk = self.before.partition_point(|&n| n < line) - 1;
        let start = chunk as u64 * CHUNK;
        let end = (start + CHUNK).min(self.size);
        Some((start..end, line - self.before[chunk]))
    }

    /// The chunk that contains the start of `line`, or the one before it.
    pub fn chunk_of(&self, line: u64) -> u64 {
        self.before.partition_point(|&n| n < line).saturating_sub(1) as u64
    }

    /// Heap memory used by the index.
    pub fn memory(&self) -> usize {
        self.before.capacity() * size_of::<u64>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str, big_endian: bool) -> Vec<u8> {
        text.encode_utf16()
            .flat_map(|u| {
                if big_endian {
                    u.to_be_bytes()
                } else {
                    u.to_le_bytes()
                }
            })
            .collect()
    }

    #[test]
    fn counts_lines_with_and_without_final_newline() {
        let mut index = LineIndex::new(Newline::Byte, 0);
        assert_eq!(index.line_count(), 0);
        index.append(b"a\nb");
        assert_eq!(index.line_count(), 2);
        assert!(index.has_partial_line());
        index.append(b"\n");
        assert_eq!(index.line_count(), 2);
        assert!(!index.has_partial_line());
    }

    #[test]
    fn a_byte_order_mark_alone_is_not_a_line() {
        let mut index = LineIndex::new(Newline::Byte, 3);
        index.append(b"\xEF\xBB\xBF");
        assert_eq!(index.line_count(), 0);
    }

    #[test]
    fn utf16_ignores_line_feed_bytes_inside_other_characters() {
        // U+0A0A and U+010A contain the byte 0x0A but are not line feeds.
        for big_endian in [false, true] {
            let newline = if big_endian {
                Newline::Utf16Be
            } else {
                Newline::Utf16Le
            };
            let data = utf16("\u{0A0A}\u{010A}\u{0A00}x\ny\n", big_endian);
            assert_eq!(newline.count(&data), 2);
            assert_eq!(newline.find_end(&data), Some(10));
            assert_eq!(newline.find_nth_end(&data, 2), Some(14));
            assert!(newline.ends_with(&data));
        }
    }

    #[test]
    fn appending_in_pieces_gives_the_same_index() {
        let data: Vec<u8> = (0..300_000u32)
            .map(|i| if i % 37 == 0 { b'\n' } else { b'x' })
            .collect();
        let mut whole = LineIndex::new(Newline::Byte, 0);
        whole.append(&data);
        let mut pieces = LineIndex::new(Newline::Byte, 0);
        for piece in data.chunks(1013) {
            pieces.append(piece);
        }
        assert_eq!(whole.before, pieces.before);
        assert_eq!(whole.line_count(), pieces.line_count());
    }

    #[test]
    fn memory_depends_on_size_not_on_line_count() {
        let mut index = LineIndex::new(Newline::Byte, 0);
        index.reserve_for(8 << 20);
        index.append(&vec![b'\n'; 8 << 20]);
        assert_eq!(index.line_count(), 8 << 20);
        assert!(index.memory() <= 129 * 8, "{}", index.memory());
    }
}
