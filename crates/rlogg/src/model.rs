//! What the two views of a tab show: which line is in which row.

use rlogg_core::document::{Document, Search, Status};
use rlogg_core::lines::{LineSet, Union};
use rlogg_core::query::Query;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Main,
    Filtered,
}

/// What the filtered view shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilterMode {
    #[default]
    MatchesAndMarks,
    Matches,
    Marks,
}

pub struct Model {
    pub doc: Arc<Document>,
    pub status: Status,
    marks: LineSet,
    mode: FilterMode,
    search: Option<Arc<Search>>,
    union: Union,
    filtered_rows: u64,
    /// Text that is being looked for with quick find.
    pub find: Option<Arc<Query>>,
}

impl Model {
    pub fn new(doc: Arc<Document>, marks: LineSet) -> Self {
        let mut model = Model {
            status: doc.status(),
            doc,
            marks,
            mode: FilterMode::default(),
            search: None,
            union: Union::default(),
            filtered_rows: 0,
            find: None,
        };
        model.refresh();
        model
    }

    /// Takes over what background threads did since the last call.
    pub fn refresh(&mut self) {
        let status = self.doc.status();
        // The first reset is the first load, and restored marks belong to it.
        if status.resets > self.status.resets && self.status.resets > 0 {
            self.marks = LineSet::new();
        }
        if !status.loading {
            // Marks from an earlier session may lie beyond the end.
            self.marks.truncate(status.line_count);
        }
        self.status = status;
        self.search = self.doc.search();
        self.count_rows();
    }

    fn count_rows(&mut self) {
        let matches = self.search.as_ref().map(|s| s.matches());
        let empty = LineSet::new();
        let matches = matches.as_deref().unwrap_or(&empty);
        self.union = match self.mode {
            FilterMode::MatchesAndMarks => Union::new(matches, &self.marks),
            _ => Union::default(),
        };
        self.filtered_rows = match self.mode {
            FilterMode::Marks => self.marks.len(),
            _ => self.union.len(matches),
        };
    }

    pub fn set_mode(&mut self, mode: FilterMode) {
        self.mode = mode;
        self.count_rows();
    }

    pub fn search(&self) -> Option<&Arc<Search>> {
        self.search.as_ref()
    }

    pub fn marks(&self) -> &LineSet {
        &self.marks
    }

    /// Marks the lines, or removes the marks if all of them are marked.
    pub fn toggle_marks(&mut self, lines: &[u64]) {
        let remove = lines.iter().all(|&l| self.marks.contains(l));
        for &line in lines {
            if remove {
                self.marks.remove(line);
            } else {
                self.marks.insert(line);
            }
        }
        self.count_rows();
    }

    pub fn clear_marks(&mut self) {
        self.marks = LineSet::new();
        self.count_rows();
    }

    pub fn row_count(&self, pane: Pane) -> u64 {
        match pane {
            Pane::Main => self.status.line_count,
            Pane::Filtered => self.filtered_rows,
        }
    }

    /// Runs `f` with a function that returns the line shown in a row.
    pub fn with_lines<R>(&self, pane: Pane, f: impl FnOnce(&dyn Fn(u64) -> Option<u64>) -> R) -> R {
        let count = self.row_count(pane);
        match (pane, self.mode) {
            (Pane::Main, _) => f(&|row| (row < count).then_some(row)),
            (Pane::Filtered, FilterMode::Marks) => f(&|row| self.marks.nth(row)),
            (Pane::Filtered, _) => {
                let empty = LineSet::new();
                let guard = self.search.as_ref().map(|s| s.matches());
                let matches = guard.as_deref().unwrap_or(&empty);
                f(&|row| (row < count).then(|| self.union.nth(matches, row))?)
            }
        }
    }

    pub fn line_at(&self, pane: Pane, row: u64) -> Option<u64> {
        self.with_lines(pane, |line| line(row))
    }

    /// The first row that shows `line` or a later one.
    pub fn row_of(&self, pane: Pane, line: u64) -> u64 {
        let row = match (pane, self.mode) {
            (Pane::Main, _) => line,
            (Pane::Filtered, FilterMode::Marks) => self.marks.count_before(line),
            (Pane::Filtered, _) => match &self.search {
                Some(search) => self.union.count_before(&search.matches(), line),
                None => self.union.count_before(&LineSet::new(), line),
            },
        };
        row.min(self.row_count(pane).saturating_sub(1))
    }

    pub fn is_match(&self, line: u64) -> bool {
        (self.search.as_ref()).is_some_and(|s| s.matches().contains(line))
    }

    /// A copy of the lines in the filtered view.
    pub fn filtered_lines(&self) -> LineSet {
        let mut lines = match (self.mode, &self.search) {
            (FilterMode::Marks, _) | (_, None) => LineSet::new(),
            (_, Some(search)) => search.matches().clone(),
        };
        if self.mode != FilterMode::Matches {
            self.marks.iter().for_each(|line| {
                lines.insert(line);
            });
        }
        lines
    }

    /// The closest mark before or after `line`.
    pub fn next_mark(&self, line: u64, forward: bool) -> Option<u64> {
        if forward {
            self.marks.nth(self.marks.count_before(line + 1))
        } else {
            let before = self.marks.count_before(line);
            before.checked_sub(1).and_then(|n| self.marks.nth(n))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rlogg_core::document::Options;
    use rlogg_core::query::QueryOptions;
    use std::time::Duration;

    fn model(text: &str, search: &str, marks: &[u64]) -> (tempfile::NamedTempFile, Model) {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), text).unwrap();
        let doc = Document::open(file.path(), Options::default(), || {}).unwrap();
        doc.start_search(Arc::new(
            Query::new(search, QueryOptions::default()).unwrap(),
        ));
        while doc.status().loading || doc.search().unwrap().is_running() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let marks = marks.iter().copied().collect();
        (file, Model::new(Arc::new(doc), marks))
    }

    fn filtered(model: &Model) -> Vec<u64> {
        (0..model.row_count(Pane::Filtered))
            .map(|row| model.line_at(Pane::Filtered, row).unwrap())
            .collect()
    }

    #[test]
    fn filtered_rows_depend_on_the_mode() {
        let (_file, mut model) = model("a\nb\na\nb\na\n", "a", &[1, 2]);
        assert_eq!(filtered(&model), [0, 1, 2, 4]);
        model.set_mode(FilterMode::Matches);
        assert_eq!(filtered(&model), [0, 2, 4]);
        model.set_mode(FilterMode::Marks);
        assert_eq!(filtered(&model), [1, 2]);
        assert!(model.filtered_lines().iter().eq([1, 2]));
        model.set_mode(FilterMode::MatchesAndMarks);
        assert!(model.filtered_lines().iter().eq([0, 1, 2, 4]));
        assert_eq!(model.line_at(Pane::Filtered, 4), None);
        assert_eq!(model.line_at(Pane::Main, 5), None);
    }

    #[test]
    fn rows_of_hidden_lines_are_those_of_the_next_line() {
        let (_file, model) = model("a\nb\na\nb\na\n", "a", &[]);
        assert_eq!(model.row_of(Pane::Filtered, 1), 1);
        assert_eq!(model.row_of(Pane::Filtered, 99), 2);
        assert_eq!(model.row_of(Pane::Main, 3), 3);
    }

    #[test]
    fn marks() {
        let (_file, mut model) = model("a\nb\nc\nd\ne\n", "x", &[1]);
        model.toggle_marks(&[1, 3]);
        assert_eq!(filtered(&model), [1, 3]);
        assert_eq!(model.next_mark(1, true), Some(3));
        assert_eq!(model.next_mark(3, true), None);
        assert_eq!(model.next_mark(3, false), Some(1));
        assert_eq!(model.next_mark(0, false), None);
        model.toggle_marks(&[1, 3]);
        assert!(model.marks().is_empty());
        model.toggle_marks(&[4]);
        model.clear_marks();
        assert_eq!(model.row_count(Pane::Filtered), 0);
    }
}
