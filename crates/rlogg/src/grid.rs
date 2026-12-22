//! Places the characters of a line on a grid of equally wide cells.
//!
//! With a grid, the position of a character follows from its column, so text
//! never has to be measured while scrolling or selecting. East Asian wide
//! characters take two cells.

use std::ops::Range;
use unicode_width::UnicodeWidthChar;

/// A character with the zero-width characters that follow it.
#[derive(Clone, Copy, Debug)]
struct Cluster {
    byte: u32,
    col: u32,
}

/// A line of text with the column of every character.
#[derive(Clone, Debug)]
pub struct GridLine {
    text: String,
    /// Empty if every byte is a printable ASCII character in its own cell.
    clusters: Vec<Cluster>,
    cols: usize,
}

/// A piece of text that can be drawn in one go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run<'a> {
    pub text: &'a str,
    pub col: usize,
    /// Whether this is an East Asian wide character.
    pub wide: bool,
}

const TAB: usize = 8;

/// Shown in place of a control character.
const CONTROL: &str = "\u{B7}";

impl GridLine {
    /// Lays out `text`. With `hide_ansi`, terminal escape sequences take no room.
    pub fn new(text: String, hide_ansi: bool) -> Self {
        if text.bytes().all(|b| matches!(b, b' '..=b'~')) {
            let cols = text.len();
            return GridLine {
                text,
                clusters: Vec::new(),
                cols,
            };
        }
        let mut clusters = Vec::with_capacity(text.len());
        let mut col = 0;
        let mut skip_to = 0;
        for (byte, c) in text.char_indices() {
            if byte < skip_to {
                continue;
            }
            if c == '\x1B' && hide_ansi {
                if let Some(len) = escape_len(&text[byte..]) {
                    skip_to = byte + len;
                    clusters.push(Cluster {
                        byte: byte as u32,
                        col: col as u32,
                    });
                    continue;
                }
            }
            let width = match c {
                '\t' => TAB - col % TAB,
                c => c.width().unwrap_or(1),
            };
            if width > 0 || clusters.is_empty() {
                clusters.push(Cluster {
                    byte: byte as u32,
                    col: col as u32,
                });
            }
            col += width;
        }
        GridLine {
            text,
            clusters,
            cols: col,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Width of the line in cells.
    pub fn cols(&self) -> usize {
        self.cols
    }

    fn is_simple(&self) -> bool {
        self.clusters.is_empty()
    }

    /// Column of the character at `byte`.
    pub fn col_of(&self, byte: usize) -> usize {
        if byte >= self.text.len() {
            return self.cols;
        }
        if self.is_simple() {
            return byte;
        }
        let i = self.clusters.partition_point(|c| c.byte as usize <= byte);
        self.clusters[i.saturating_sub(1)].col as usize
    }

    /// Start of the character that covers `col`, or the end of the line.
    pub fn byte_at(&self, col: usize) -> usize {
        if col >= self.cols {
            return self.text.len();
        }
        if self.is_simple() {
            return col;
        }
        let i = self.clusters.partition_point(|c| c.col as usize <= col);
        self.clusters[i.saturating_sub(1)].byte as usize
    }

    /// The boundary between two characters that is closest to a position in
    /// cells, for placing a caret with the mouse.
    pub fn nearest_boundary(&self, pos: f64) -> usize {
        let byte = self.byte_at(pos.max(0.0) as usize);
        let next = byte + self.text[byte..].chars().next().map_or(0, char::len_utf8);
        let (left, right) = (self.col_of(byte) as f64, self.col_of(next) as f64);
        if pos - left > right - pos {
            next
        } else {
            byte
        }
    }

    /// The word around `byte`, for double clicks.
    pub fn word_at(&self, byte: usize) -> Range<usize> {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let Some(c) = self.text[byte..].chars().next() else {
            return byte..byte;
        };
        if !is_word(c) {
            return byte..byte + c.len_utf8();
        }
        let start = self.text[..byte].rfind(|c| !is_word(c)).map_or(0, |i| {
            i + self.text[i..].chars().next().map_or(0, char::len_utf8)
        });
        let end = self.text[byte..]
            .find(|c| !is_word(c))
            .map_or(self.text.len(), |i| byte + i);
        start..end
    }

    /// Splits the characters in `bytes` that touch `cols` into drawable runs.
    pub fn runs(&self, bytes: Range<usize>, cols: Range<usize>, mut draw: impl FnMut(Run<'_>)) {
        let start = bytes.start.max(self.byte_at(cols.start));
        let end = bytes.end.min(self.byte_at(cols.end.saturating_add(1)));
        if start >= end {
            return;
        }
        if self.is_simple() {
            draw(Run {
                text: &self.text[start..end],
                col: start,
                wide: false,
            });
            return;
        }
        let first = self.clusters.partition_point(|c| (c.byte as usize) < start);
        // Narrow characters are joined. A wide one gets a run of its own, since
        // its glyph is seldom exactly two cells wide.
        let mut run: Option<(usize, usize)> = None;
        let flush = |run: &mut Option<(usize, usize)>, until: usize, draw: &mut dyn FnMut(Run)| {
            if let Some((byte, col)) = run.take() {
                draw(Run {
                    text: &self.text[byte..until],
                    col,
                    wide: false,
                });
            }
        };
        for (i, cluster) in self.clusters.iter().enumerate().skip(first) {
            let (byte, col) = (cluster.byte as usize, cluster.col as usize);
            if byte >= end {
                break;
            }
            let (next_byte, next_col) = self
                .clusters
                .get(i + 1)
                .map_or((self.text.len(), self.cols), |c| {
                    (c.byte as usize, c.col as usize)
                });
            let c = self.text[byte..].chars().next().unwrap_or(' ');
            if c.is_control() {
                flush(&mut run, byte, &mut draw);
                // Tabs and hidden escape sequences leave no trace.
                if c != '\t' && next_col > col {
                    draw(Run {
                        text: CONTROL,
                        col,
                        wide: false,
                    });
                }
            } else if next_col - col > 1 {
                flush(&mut run, byte, &mut draw);
                draw(Run {
                    text: &self.text[byte..next_byte],
                    col,
                    wide: true,
                });
            } else {
                run.get_or_insert((byte, col));
            }
        }
        flush(&mut run, end, &mut draw);
    }
}

/// Length of the terminal escape sequence at the start of `text`.
fn escape_len(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(1) != Some(&b'[') {
        return None;
    }
    let end = bytes[2..]
        .iter()
        .position(|b| !matches!(b, b' '..=b'?'))
        .map(|i| i + 2)?;
    matches!(bytes[end], b'@'..=b'~').then_some(end + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(line: &GridLine, bytes: Range<usize>, cols: Range<usize>) -> Vec<(String, usize)> {
        let mut result = Vec::new();
        line.runs(bytes, cols, |r| result.push((r.text.to_owned(), r.col)));
        result
    }

    fn grid(text: &str) -> GridLine {
        GridLine::new(text.to_owned(), true)
    }

    fn all(text: &str) -> Vec<(String, usize)> {
        runs(&grid(text), 0..text.len(), 0..1000)
    }

    fn run(text: &str, col: usize) -> (String, usize) {
        (text.to_owned(), col)
    }

    #[test]
    fn plain_text_is_one_run() {
        let line = grid("hello world");
        assert_eq!(line.cols(), 11);
        assert_eq!(all("hello world"), [run("hello world", 0)]);
        assert_eq!(runs(&line, 0..11, 6..8), [run("wor", 6)]);
        assert_eq!(runs(&line, 2..4, 0..80), [run("ll", 2)]);
        assert_eq!(all(""), []);
    }

    #[test]
    fn wide_characters_take_two_cells() {
        let line = grid("a中文b");
        assert_eq!(line.cols(), 6);
        assert_eq!(
            all("a中文b"),
            [run("a", 0), run("中", 1), run("文", 3), run("b", 5)]
        );
        assert_eq!(
            (line.col_of(4), line.byte_at(2), line.byte_at(3)),
            (3, 1, 4)
        );
        // A wide character that is cut by the left edge is still drawn.
        assert_eq!(runs(&line, 0..8, 2..3)[0], run("中", 1));
    }

    #[test]
    fn combining_characters_stay_with_their_base() {
        let line = grid("e\u{301}x");
        assert_eq!(line.cols(), 2);
        assert_eq!(all("e\u{301}x"), [run("e\u{301}x", 0)]);
        assert_eq!(line.byte_at(1), 3);
    }

    #[test]
    fn tabs_align_to_eight_cells() {
        let line = grid("ab\tc\t\td");
        assert_eq!(all("ab\tc\t\td"), [run("ab", 0), run("c", 8), run("d", 24)]);
        assert_eq!(line.byte_at(5), 2);
    }

    #[test]
    fn escape_sequences_are_hidden_on_request() {
        let text = "\x1B[1;31mred\x1B[0m!";
        assert_eq!(grid(text).cols(), 4);
        assert_eq!(all(text), [run("red", 0), run("!", 3)]);
        assert_eq!(GridLine::new(text.to_owned(), false).cols(), text.len());
        // Not a complete sequence, so it is shown.
        assert_eq!(all("\x1B[1"), [run("\u{B7}", 0), run("[1", 1)]);
    }

    #[test]
    fn control_characters_are_visible() {
        assert_eq!(all("a\0b"), [run("a", 0), run("\u{B7}", 1), run("b", 2)]);
    }

    #[test]
    fn mouse_positions_snap_to_the_closest_boundary() {
        let line = grid("a中b");
        assert_eq!(line.nearest_boundary(0.4), 0);
        assert_eq!(line.nearest_boundary(0.6), 1);
        assert_eq!(line.nearest_boundary(1.9), 1);
        assert_eq!(line.nearest_boundary(2.1), 4);
        assert_eq!(line.nearest_boundary(99.0), 5);
        assert_eq!(line.nearest_boundary(-3.0), 0);
    }

    #[test]
    fn words() {
        let line = grid("foo_1, 錯誤=x");
        assert_eq!(line.word_at(2), 0..5);
        assert_eq!(line.word_at(5), 5..6);
        assert_eq!(&line.text()[line.word_at(7)], "錯誤");
        assert_eq!(line.word_at(line.text().len()).len(), 0);
    }
}
