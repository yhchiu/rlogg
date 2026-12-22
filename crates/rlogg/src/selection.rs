//! What is selected in a view. Lines are identified by their number in the
//! file, so a selection stays valid while a filtered view gains rows.

use std::ops::{Range, RangeInclusive};

/// A position between two characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub line: u64,
    pub byte: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Selection {
    #[default]
    None,
    /// Whole lines. `head` is the end that moves.
    Lines { anchor: u64, head: u64 },
    /// Part of a single line.
    Text { line: u64, bytes: Range<usize> },
}

impl Selection {
    pub fn line(line: u64) -> Self {
        Selection::Lines {
            anchor: line,
            head: line,
        }
    }

    /// The selection made by dragging between two points.
    pub fn between(anchor: Point, head: Point) -> Self {
        if anchor.line == head.line {
            if anchor.byte == head.byte {
                return Selection::line(head.line);
            }
            Selection::Text {
                line: head.line,
                bytes: anchor.byte.min(head.byte)..anchor.byte.max(head.byte),
            }
        } else {
            Selection::Lines {
                anchor: anchor.line,
                head: head.line,
            }
        }
    }

    /// Moves the end of the selection to `line`.
    pub fn extend_to(&self, line: u64) -> Self {
        let anchor = match self {
            Selection::None => line,
            Selection::Lines { anchor, .. } => *anchor,
            Selection::Text { line, .. } => *line,
        };
        Selection::Lines { anchor, head: line }
    }

    /// First and last selected line.
    pub fn lines(&self) -> Option<RangeInclusive<u64>> {
        match self {
            Selection::None => None,
            Selection::Lines { anchor, head } => Some(*anchor.min(head)..=*anchor.max(head)),
            Selection::Text { line, .. } => Some(*line..=*line),
        }
    }

    /// The line that keyboard commands act on.
    pub fn current_line(&self) -> Option<u64> {
        match self {
            Selection::None => None,
            Selection::Lines { head, .. } => Some(*head),
            Selection::Text { line, .. } => Some(*line),
        }
    }

    pub fn has_whole_line(&self, line: u64) -> bool {
        matches!(self, Selection::Lines { .. }) && self.lines().is_some_and(|l| l.contains(&line))
    }

    /// The selected part of `line`, if only a part is selected.
    pub fn text_in(&self, wanted: u64) -> Option<Range<usize>> {
        match self {
            Selection::Text { line, bytes } if *line == wanted => Some(bytes.clone()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(line: u64, byte: usize) -> Point {
        Point { line, byte }
    }

    #[test]
    fn dragging_inside_a_line_selects_text() {
        let selection = Selection::between(point(3, 9), point(3, 4));
        assert_eq!(selection.text_in(3), Some(4..9));
        assert_eq!(selection.text_in(4), None);
        assert!(!selection.has_whole_line(3));
        assert_eq!(selection.current_line(), Some(3));
    }

    #[test]
    fn dragging_across_lines_selects_whole_lines() {
        let selection = Selection::between(point(5, 2), point(3, 4));
        assert_eq!(selection.lines(), Some(3..=5));
        assert!(selection.has_whole_line(4));
        assert_eq!(selection.current_line(), Some(3));
        assert_eq!(selection.extend_to(9).lines(), Some(5..=9));
    }

    #[test]
    fn a_click_selects_the_line() {
        let selection = Selection::between(point(5, 2), point(5, 2));
        assert_eq!(selection, Selection::line(5));
        assert_eq!(Selection::None.extend_to(7), Selection::line(7));
        assert_eq!(Selection::None.lines(), None);
    }
}
