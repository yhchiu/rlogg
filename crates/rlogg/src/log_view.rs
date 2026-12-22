//! The widget that shows log lines, with line numbers, marks and scroll bars.
//!
//! It draws everything itself and only ever reads the lines that are visible.

use crate::grid::GridLine;
use crate::look::{Look, LOG_FONT};
use crate::model::{Model, Pane};
use crate::scroll;
use crate::selection::{Point, Selection};
use fltk::app::{self, MouseButton, MouseWheel};
use fltk::draw;
use fltk::enums::{Color, Cursor, Event, FrameType, Key};
use fltk::prelude::*;
use fltk::widget::Widget;
use std::cell::{Ref, RefCell};
use std::ops::Range;
use std::rc::Rc;

/// Longer lines are cut on screen. Copying and saving still use all of it.
pub const DISPLAY_CAP: usize = 64 * 1024;
const BAR: i32 = 15;
const WHEEL_ROWS: i64 = 3;
/// How often the view scrolls while the mouse is dragged outside of it.
const AUTO_SCROLL: f64 = 0.04;

#[derive(Clone, Debug, PartialEq)]
pub enum ViewEvent {
    Selected,
    /// The user scrolled away from the end while following.
    FollowStopped,
    ToggleMark,
    Menu,
    Zoom(i32),
    /// A key without a modifier that stands for a command.
    Command(char),
}

/// A part of a line that is painted differently.
#[derive(Clone, Debug)]
struct Overlay {
    bytes: Range<usize>,
    text: Option<Color>,
    background: Option<Color>,
}

struct CachedLine {
    number: u64,
    grid: GridLine,
    truncated: bool,
    text: Option<Color>,
    background: Option<Color>,
    overlays: Vec<Overlay>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// Selecting, with the position where it began.
    Text(Point),
    /// Moving a thumb, with the distance from its top or left to the mouse.
    Vertical(i32),
    Horizontal(i32),
}

/// Sizes that follow from the widget's size and the font.
#[derive(Clone, Copy, Debug, Default)]
struct Metrics {
    row_h: i32,
    descent: i32,
    cell_w: f64,
    /// Width of the area with line numbers and marks.
    gutter: i32,
    text_w: i32,
    text_h: i32,
    /// Whole rows and columns that fit.
    rows: u64,
    cols: usize,
}

/// What the overview beside the text was computed for. `refresh` clears it,
/// because another search can have the same number of matches.
#[derive(Clone, Debug, Default, PartialEq)]
struct TicksKey {
    height: i32,
    lines: u64,
    matches: u64,
    marks: u64,
}

#[derive(Default)]
struct Ticks {
    key: TicksKey,
    matches: Vec<(i32, i32)>,
    marks: Vec<(i32, i32)>,
}

struct State {
    pane: Pane,
    model: Rc<RefCell<Model>>,
    look: Rc<RefCell<Look>>,
    emit: Box<dyn Fn(ViewEvent)>,
    /// First visible row and column.
    top: u64,
    left: usize,
    /// Longest line seen so far, for the horizontal scroll bar.
    max_cols: usize,
    selection: Selection,
    /// How often the file had been replaced at the last refresh.
    resets: u64,
    follow: bool,
    metrics: Metrics,
    lines: Vec<CachedLine>,
    /// First row in `lines`, unless they have to be read again.
    loaded_top: Option<u64>,
    ticks: Ticks,
    drag: Option<Drag>,
    auto_scrolling: bool,
}

#[derive(Clone)]
pub struct LogView {
    widget: Widget,
    state: Rc<RefCell<State>>,
}

impl LogView {
    pub fn new(
        pane: Pane,
        model: Rc<RefCell<Model>>,
        look: Rc<RefCell<Look>>,
        emit: impl Fn(ViewEvent) + 'static,
    ) -> Self {
        let state = Rc::new(RefCell::new(State {
            pane,
            model,
            look,
            emit: Box::new(emit),
            top: 0,
            left: 0,
            max_cols: 0,
            selection: Selection::None,
            resets: 0,
            follow: false,
            metrics: Metrics::default(),
            lines: Vec::new(),
            loaded_top: None,
            ticks: Ticks::default(),
            drag: None,
            auto_scrolling: false,
        }));
        let mut widget = Widget::default();
        widget.set_frame(FrameType::NoBox);
        let s = state.clone();
        widget.draw(move |w| s.borrow_mut().draw(w));
        let s = state.clone();
        widget.handle(move |w, event| handle(&s, w, event));
        LogView { widget, state }
    }

    pub fn widget(&self) -> &Widget {
        &self.widget
    }

    /// Shows changes of the document, the search, the marks or the look.
    pub fn refresh(&mut self) {
        self.state.borrow_mut().refresh();
        self.widget.redraw();
    }

    pub fn selection(&self) -> Ref<'_, Selection> {
        Ref::map(self.state.borrow(), |s| &s.selection)
    }

    pub fn follow(&self) -> bool {
        self.state.borrow().follow
    }

    pub fn set_follow(&mut self, follow: bool) {
        let mut state = self.state.borrow_mut();
        state.follow = follow;
        let top = state.top;
        state.scroll_to(top);
        drop(state);
        self.widget.redraw();
    }

    /// The first line on screen.
    pub fn top_line(&self) -> u64 {
        let state = self.state.borrow();
        let model = state.model.borrow();
        model.line_at(state.pane, state.top).unwrap_or(0)
    }

    pub fn set_top_line(&mut self, line: u64) {
        let mut state = self.state.borrow_mut();
        let row = state.model.borrow().row_of(state.pane, line);
        state.scroll_to(row);
        drop(state);
        self.widget.redraw();
    }

    /// Selects a line and scrolls to it if it is not visible.
    pub fn go_to(&mut self, line: u64) {
        let mut state = self.state.borrow_mut();
        state.stop_following();
        state.selection = Selection::line(line);
        state.reveal(line);
        drop(state);
        self.widget.redraw();
    }

    /// Selects `bytes` of a line and scrolls until they are visible.
    pub fn go_to_text(&mut self, line: u64, bytes: Range<usize>) {
        self.go_to(line);
        let mut state = self.state.borrow_mut();
        state.load();
        let cols = (state.lines.iter().find(|l| l.number == line))
            .map(|l| l.grid.col_of(bytes.start)..l.grid.col_of(bytes.end));
        if let Some(cols) = cols {
            let visible = state.metrics.cols.max(1);
            if cols.start < state.left || cols.end > state.left + visible {
                state.left = if cols.end <= visible {
                    0
                } else {
                    cols.start.saturating_sub(visible / 4)
                };
            }
        }
        state.selection = Selection::Text { line, bytes };
        drop(state);
        self.widget.redraw();
    }

    pub fn select_all(&mut self) {
        let mut state = self.state.borrow_mut();
        let model = state.model.clone();
        let (model, pane) = (model.borrow(), state.pane);
        let last = model.row_count(pane).saturating_sub(1);
        if let (Some(anchor), Some(head)) = (model.line_at(pane, 0), model.line_at(pane, last)) {
            state.selection = Selection::Lines { anchor, head };
        }
        (state.emit)(ViewEvent::Selected);
        drop(state);
        self.widget.redraw();
    }

    pub fn take_focus(&mut self) {
        let _ = self.widget.take_focus();
    }
}

impl State {
    fn row_count(&self) -> u64 {
        self.model.borrow().row_count(self.pane)
    }

    fn max_top(&self) -> u64 {
        self.row_count().saturating_sub(self.metrics.rows.max(1))
    }

    fn scroll_to(&mut self, row: u64) {
        let max = self.max_top();
        self.top = if self.follow { max } else { row.min(max) };
    }

    fn stop_following(&mut self) {
        if self.follow {
            self.follow = false;
            (self.emit)(ViewEvent::FollowStopped);
        }
    }

    fn scroll_by(&mut self, rows: i64) {
        if rows < 0 {
            self.stop_following();
        }
        self.scroll_to(self.top.saturating_add_signed(rows));
    }

    fn scroll_cols(&mut self, cols: isize) {
        let max = self.max_cols.saturating_sub(self.metrics.cols);
        self.left = self.left.saturating_add_signed(cols).min(max);
    }

    fn reveal(&mut self, line: u64) {
        let row = self.model.borrow().row_of(self.pane, line);
        self.scroll_to(scroll::reveal(self.top, self.metrics.rows, row));
    }

    fn refresh(&mut self) {
        self.loaded_top = None;
        self.ticks.key = TicksKey::default();
        let resets = self.model.borrow().status.resets;
        if self.resets != resets {
            // The file has other content now.
            self.resets = resets;
            self.selection = Selection::None;
            self.max_cols = 0;
            self.left = 0;
        }
        self.scroll_to(self.top);
    }

    /// Needs the font to be set.
    fn measure(&mut self, w: &Widget) {
        const SAMPLE: &str = "0000000000000000000000000000000000000000000000000000000000000000";
        let row_h = draw::height().max(1);
        let cell_w = (draw::width(SAMPLE) / SAMPLE.len() as f64).max(1.0);
        let lines = self.model.borrow().status.line_count;
        let digits = lines.max(1).ilog10().max(3) + 1;
        let number_w = if self.look.borrow().line_numbers {
            (f64::from(digits) * cell_w) as i32 + 8
        } else {
            0
        };
        let gutter = number_w + row_h.min(20);
        let text_w = (w.w() - gutter - BAR).max(0);
        let cols = (f64::from(text_w - 4) / cell_w).max(0.0) as usize;
        let bar_h = if self.max_cols > cols { BAR } else { 0 };
        let text_h = (w.h() - bar_h).max(0);
        self.metrics = Metrics {
            row_h,
            descent: draw::descent(),
            cell_w,
            gutter,
            text_w,
            text_h,
            rows: (text_h / row_h) as u64,
            cols,
        };
    }

    /// Reads the visible lines if they are not loaded yet.
    fn load(&mut self) {
        if self.loaded_top == Some(self.top) {
            return;
        }
        let model = self.model.borrow();
        let look = self.look.borrow();
        let rows = self.top..self.top + self.metrics.rows + 1;
        let numbers: Vec<u64> = model.with_lines(self.pane, |line| rows.map_while(line).collect());
        // A file that cannot be read right now shows nothing. The status bar
        // tells the reason.
        let lines = model
            .doc
            .read_lines(numbers, DISPLAY_CAP)
            .unwrap_or_default();
        let query = model.search().map(|s| s.query().clone());
        self.lines = lines
            .into_iter()
            .map(|line| {
                let mut cached = CachedLine {
                    number: line.number,
                    truncated: line.truncated,
                    grid: GridLine::new(line.text, look.hide_ansi),
                    text: None,
                    background: None,
                    overlays: Vec::new(),
                };
                let text = cached.grid.text();
                for rule in &look.highlighters {
                    if rule.whole_line {
                        // The first matching rule decides.
                        let undecided = cached.text.is_none() && cached.background.is_none();
                        if undecided && rule.query.is_match(text) {
                            cached.text = rule.foreground;
                            cached.background = rule.background;
                        }
                    } else {
                        let spans = rule.query.spans(text).into_iter();
                        cached.overlays.extend(spans.map(|bytes| Overlay {
                            bytes,
                            text: rule.foreground,
                            background: rule.background,
                        }));
                    }
                }
                let palette = look.palette;
                for (query, color, background) in [
                    (&query, palette.search_text, palette.search),
                    (&model.find, palette.find_text, palette.find),
                ] {
                    let spans = query.iter().flat_map(|q| q.spans(text));
                    cached.overlays.extend(spans.map(|bytes| Overlay {
                        bytes,
                        text: Some(color),
                        background: Some(background),
                    }));
                }
                cached
            })
            .collect();
        let widest = self.lines.iter().map(|l| l.grid.cols()).max().unwrap_or(0);
        self.max_cols = self.max_cols.max(widest);
        self.loaded_top = Some(self.top);
    }

    fn draw(&mut self, w: &Widget) {
        let look = self.look.clone();
        let look = look.borrow();
        let palette = look.palette;
        draw::set_font(LOG_FONT, look.font_size);
        self.measure(w);
        self.scroll_to(self.top);
        self.load();
        if self.metrics.text_h == w.h() && self.max_cols > self.metrics.cols {
            // The first long line makes room for the horizontal scroll bar.
            self.measure(w);
            self.scroll_to(self.top);
            self.load();
        }
        let m = self.metrics;
        let (x, y) = (w.x(), w.y());

        draw::push_clip(x, y, w.w(), w.h());
        draw::draw_rect_fill(x, y, m.gutter, w.h(), palette.gutter);
        draw::draw_rect_fill(x + m.gutter, y, m.text_w, m.text_h, palette.background);

        let model = self.model.clone();
        let model = model.borrow();
        draw::push_clip(x, y, m.gutter + m.text_w, m.text_h);
        for (i, line) in self.lines.iter().enumerate() {
            let row_y = y + i as i32 * m.row_h;
            let baseline = row_y + m.row_h - m.descent;
            let selected = self.selection.has_whole_line(line.number);

            let dot = (m.row_h / 3).clamp(4, 8);
            let (dot_x, dot_y) = (x + 5, row_y + (m.row_h - dot) / 2);
            if model.marks().contains(line.number) {
                draw::draw_rect_fill(dot_x - 2, dot_y - 2, dot + 4, dot + 4, palette.mark);
            } else if self.pane == Pane::Main && model.is_match(line.number) {
                draw::draw_rect_fill(dot_x, dot_y, dot, dot, palette.find);
            }
            if look.line_numbers {
                let number = (line.number + 1).to_string();
                let width = (number.len() as f64 * m.cell_w).ceil() as i32;
                draw::set_draw_color(palette.gutter_text);
                draw::draw_text(&number, x + m.gutter - width - 6, baseline);
            }
            draw::push_clip(x + m.gutter, row_y, m.text_w, m.row_h);
            self.draw_line(line, x + m.gutter + 4, row_y, baseline, selected, &look);
            draw::pop_clip();
        }
        draw::pop_clip();

        self.draw_vertical_bar(x + m.gutter + m.text_w, y, w.h(), &look, &model);
        if m.text_h < w.h() {
            let bar_y = y + m.text_h;
            draw::draw_rect_fill(x + m.gutter, bar_y, m.text_w, BAR, palette.track);
            let (pos, size) = self.horizontal_thumb();
            let thumb_x = x + m.gutter + pos;
            draw::draw_rect_fill(thumb_x, bar_y + 3, size, BAR - 6, palette.thumb);
        }
        if app::focus().is_some_and(|f| f.is_same(w)) {
            draw::draw_rect_with_color(x, y, w.w(), w.h(), palette.mark);
        }
        draw::pop_clip();
    }

    fn draw_line(
        &self,
        line: &CachedLine,
        x: i32,
        y: i32,
        baseline: i32,
        selected: bool,
        look: &Look,
    ) {
        let m = self.metrics;
        let palette = look.palette;
        let grid = &line.grid;
        let col_x = |col: usize| x + ((col as f64 - self.left as f64) * m.cell_w).round() as i32;
        if selected {
            draw::draw_rect_fill(x - 4, y, m.text_w, m.row_h, palette.selection);
        } else if let Some(color) = line.background {
            draw::draw_rect_fill(x - 4, y, m.text_w, m.row_h, color);
        }

        let cols = self.left..self.left + m.cols + 1;
        let visible = grid.byte_at(cols.start)..grid.byte_at(cols.end);
        let part = self.selection.text_in(line.number).map(|bytes| Overlay {
            bytes,
            text: None,
            background: Some(palette.selection),
        });
        let overlays: Vec<&Overlay> = line
            .overlays
            .iter()
            .chain(&part)
            .filter(|o| o.bytes.start <= visible.end && o.bytes.end > visible.start)
            .collect();

        // Cut the line wherever an overlay starts or ends. Later overlays are
        // on top.
        let mut cuts = vec![visible.start, visible.end];
        for overlay in &overlays {
            let ends = [overlay.bytes.start, overlay.bytes.end];
            cuts.extend(ends.map(|b| b.clamp(visible.start, visible.end)));
        }
        cuts.sort_unstable();
        cuts.dedup();
        for cut in cuts.windows(2) {
            let bytes = cut[0]..cut[1];
            let mut text = line.text.unwrap_or(palette.text);
            let mut background = None;
            for overlay in &overlays {
                if overlay.bytes.start <= bytes.start && overlay.bytes.end >= bytes.end {
                    text = overlay.text.unwrap_or(text);
                    background = overlay.background.or(background);
                }
            }
            if let Some(color) = background {
                let left = col_x(grid.col_of(bytes.start));
                let right = col_x(grid.col_of(bytes.end));
                draw::draw_rect_fill(left, y, right - left, m.row_h, color);
            }
            draw::set_draw_color(text);
            grid.runs(bytes, cols.clone(), |run| {
                let other_font = run.wide && look.wide_font != LOG_FONT;
                if other_font {
                    draw::set_font(look.wide_font, look.font_size);
                }
                draw::draw_text(run.text, col_x(run.col), baseline);
                if other_font {
                    draw::set_font(LOG_FONT, look.font_size);
                }
            });
        }
        if line.truncated && grid.cols() < cols.end {
            draw::set_draw_color(palette.gutter_text);
            draw::draw_text("\u{2026} (cut)", col_x(grid.cols() + 1), baseline);
        }
    }

    fn draw_vertical_bar(&mut self, x: i32, y: i32, h: i32, look: &Look, model: &Model) {
        let palette = look.palette;
        draw::draw_rect_fill(x, y, BAR, h, palette.track);
        let (pos, size) = scroll::thumb(h, self.row_count(), self.metrics.rows, self.top);
        if size < h {
            draw::draw_rect_fill(x + 3, y + pos, BAR - 6, size, palette.thumb);
        }
        if self.pane != Pane::Main {
            return;
        }
        let matches = model.search().map(|s| s.matches());
        let key = TicksKey {
            height: h,
            lines: model.status.line_count,
            matches: matches.as_ref().map_or(0, |m| m.len()),
            marks: model.marks().len(),
        };
        if self.ticks.key != key {
            let lines = key.lines;
            self.ticks = Ticks {
                matches: matches
                    .map(|m| scroll::ticks(h, lines, |r| m.count_in(r)))
                    .unwrap_or_default(),
                marks: scroll::ticks(h, lines, |r| model.marks().count_in(r)),
                key,
            };
        }
        for &(top, height) in &self.ticks.matches {
            draw::draw_rect_fill(x, y + top, 5, height.max(2), palette.find);
        }
        for &(top, height) in &self.ticks.marks {
            draw::draw_rect_fill(x + BAR - 5, y + top, 5, height.max(2), palette.mark);
        }
    }

    fn horizontal_thumb(&self) -> (i32, i32) {
        let m = self.metrics;
        scroll::thumb(
            m.text_w,
            self.max_cols as u64,
            m.cols as u64,
            self.left as u64,
        )
    }

    /// The position in the text that is closest to the mouse.
    fn point_at(&mut self, w: &Widget, mouse_x: i32, mouse_y: i32) -> Option<Point> {
        self.load();
        let m = self.metrics;
        let row = (mouse_y - w.y()).clamp(0, (m.text_h - 1).max(0)) / m.row_h.max(1);
        let line = self.lines.get(row as usize).or(self.lines.last())?;
        let cell = f64::from(mouse_x - w.x() - m.gutter - 4) / m.cell_w + self.left as f64;
        Some(Point {
            line: line.number,
            byte: line.grid.nearest_boundary(cell),
        })
    }

    fn select(&mut self, selection: Selection) {
        if self.selection != selection {
            self.selection = selection;
            (self.emit)(ViewEvent::Selected);
        }
    }

    fn press(&mut self, w: &Widget) -> bool {
        let m = self.metrics;
        let (x, y) = (app::event_x() - w.x(), app::event_y() - w.y());
        if x >= m.gutter + m.text_w {
            let (pos, size) = scroll::thumb(w.h(), self.row_count(), m.rows, self.top);
            // A click beside the thumb jumps there and starts dragging.
            let grip = if (pos..pos + size).contains(&y) {
                y - pos
            } else {
                size / 2
            };
            self.drag = Some(Drag::Vertical(grip));
            self.dragged(w);
            return true;
        }
        if y >= m.text_h && x >= m.gutter {
            let (pos, size) = self.horizontal_thumb();
            let thumb_x = x - m.gutter;
            let grip = if (pos..pos + size).contains(&thumb_x) {
                thumb_x - pos
            } else {
                size / 2
            };
            self.drag = Some(Drag::Horizontal(grip));
            self.dragged(w);
            return true;
        }
        let Some(point) = self.point_at(w, app::event_x(), app::event_y()) else {
            return true;
        };
        if app::event_mouse_button() == MouseButton::Right {
            let inside = (self.selection.lines()).is_some_and(|l| l.contains(&point.line));
            if !inside {
                self.select(Selection::line(point.line));
            }
            (self.emit)(ViewEvent::Menu);
            return true;
        }
        if x < m.gutter {
            self.select(Selection::line(point.line));
            (self.emit)(ViewEvent::ToggleMark);
            return true;
        }
        if app::is_event_shift() {
            self.select(self.selection.extend_to(point.line));
        } else if app::event_clicks_num() == 1 {
            let line = self.lines.iter().find(|l| l.number == point.line);
            let bytes = line.map_or(0..0, |l| l.grid.word_at(point.byte));
            if !bytes.is_empty() {
                self.select(Selection::Text {
                    line: point.line,
                    bytes,
                });
            }
        } else {
            self.drag = Some(Drag::Text(point));
            self.select(Selection::line(point.line));
        }
        true
    }

    /// Handles a mouse move with a pressed button. Returns whether the view has
    /// to keep scrolling because the mouse is above or below it.
    fn dragged(&mut self, w: &Widget) -> bool {
        let m = self.metrics;
        let (x, y) = (app::event_x() - w.x(), app::event_y() - w.y());
        match self.drag {
            Some(Drag::Vertical(grip)) => {
                let total = self.row_count();
                let row = scroll::first_for_thumb(w.h(), total, m.rows, y - grip);
                if row < self.max_top() {
                    self.stop_following();
                }
                self.scroll_to(row);
                false
            }
            Some(Drag::Horizontal(grip)) => {
                let total = self.max_cols as u64;
                let pos = x - m.gutter - grip;
                self.left = scroll::first_for_thumb(m.text_w, total, m.cols as u64, pos) as usize;
                false
            }
            Some(Drag::Text(anchor)) => {
                let outside = if y < 0 {
                    y / m.row_h.max(1) - 1
                } else if y >= m.text_h {
                    (y - m.text_h) / m.row_h.max(1) + 1
                } else {
                    0
                };
                if outside != 0 {
                    self.scroll_by(i64::from(outside));
                }
                if let Some(head) = self.point_at(w, app::event_x(), app::event_y()) {
                    self.select(Selection::between(anchor, head));
                }
                outside != 0
            }
            None => false,
        }
    }

    fn move_selection(&mut self, rows: i64, extend: bool) {
        let count = self.row_count();
        if count == 0 {
            return;
        }
        let line = {
            let model = self.model.borrow();
            let row = match self.selection.current_line() {
                Some(line) => model
                    .row_of(self.pane, line)
                    .saturating_add_signed(rows)
                    .min(count - 1),
                None => self.top,
            };
            model.line_at(self.pane, row)
        };
        let Some(line) = line else { return };
        if rows < 0 {
            self.stop_following();
        }
        let selection = if extend {
            self.selection.extend_to(line)
        } else {
            Selection::line(line)
        };
        self.select(selection);
        self.reveal(line);
    }

    fn key(&mut self) -> bool {
        if app::is_event_alt() {
            return false;
        }
        let (shift, ctrl) = (app::is_event_shift(), app::is_event_command());
        let page = self.metrics.rows.saturating_sub(1).max(1) as i64;
        match app::event_key() {
            Key::Up if !ctrl => self.move_selection(-1, shift),
            Key::Down if !ctrl => self.move_selection(1, shift),
            Key::PageUp => self.move_selection(-page, shift),
            Key::PageDown => self.move_selection(page, shift),
            Key::Home if ctrl => self.move_selection(i64::MIN, shift),
            Key::End if ctrl => self.move_selection(i64::MAX, shift),
            Key::Home => self.left = 0,
            Key::End => self.scroll_cols(isize::MAX),
            Key::Left => self.scroll_cols(-8),
            Key::Right => self.scroll_cols(8),
            _ if ctrl => return false,
            _ => match app::event_text().chars().next() {
                Some('j') => self.move_selection(1, false),
                Some('k') => self.move_selection(-1, false),
                Some('h') => self.scroll_cols(-8),
                Some('l') => self.scroll_cols(8),
                Some('g') => self.move_selection(i64::MIN, false),
                Some('G') => self.move_selection(i64::MAX, false),
                Some(c @ ('f' | 'm' | 'n' | 'N' | '[' | ']' | '/')) => {
                    (self.emit)(ViewEvent::Command(c))
                }
                _ => return false,
            },
        }
        true
    }

    fn wheel(&mut self) -> bool {
        let steps = |direction| match direction {
            MouseWheel::Up | MouseWheel::Left => -1i64,
            MouseWheel::Down | MouseWheel::Right => 1,
            MouseWheel::None => 0,
        };
        let (dx, dy) = (steps(app::event_dx()), steps(app::event_dy()));
        if app::is_event_command() {
            (self.emit)(ViewEvent::Zoom(-dy as i32));
        } else if app::is_event_shift() || dx != 0 {
            self.scroll_cols(((dx + dy) * 8) as isize);
        } else {
            self.scroll_by(dy * WHEEL_ROWS);
        }
        true
    }
}

fn handle(state: &Rc<RefCell<State>>, w: &mut Widget, event: Event) -> bool {
    match event {
        Event::Push => {
            let _ = w.take_focus();
            let handled = state.borrow_mut().press(w);
            w.redraw();
            handled
        }
        Event::Drag => {
            let keep_scrolling = state.borrow_mut().dragged(w);
            w.redraw();
            if keep_scrolling && !state.borrow().auto_scrolling {
                state.borrow_mut().auto_scrolling = true;
                auto_scroll(state.clone(), w.clone());
            }
            true
        }
        Event::Released => {
            state.borrow_mut().drag = None;
            true
        }
        Event::MouseWheel => {
            let handled = state.borrow_mut().wheel();
            w.redraw();
            handled
        }
        Event::KeyDown => {
            let handled = state.borrow_mut().key();
            if handled {
                w.redraw();
            }
            handled
        }
        Event::Focus | Event::Unfocus => {
            w.redraw();
            true
        }
        Event::Enter | Event::Move => {
            let m = state.borrow().metrics;
            let (x, y) = (app::event_x() - w.x(), app::event_y() - w.y());
            let over_text = (m.gutter..m.gutter + m.text_w).contains(&x) && y < m.text_h;
            draw::set_cursor(if over_text {
                Cursor::Insert
            } else {
                Cursor::Default
            });
            true
        }
        Event::Leave => {
            draw::set_cursor(Cursor::Default);
            true
        }
        _ => false,
    }
}

/// Scrolls while the mouse is held outside of the view without moving.
fn auto_scroll(state: Rc<RefCell<State>>, mut w: Widget) {
    app::add_timeout3(AUTO_SCROLL, move |handle| {
        if w.was_deleted() {
            return;
        }
        let keep_scrolling = {
            let mut state = state.borrow_mut();
            let keep_scrolling = state.dragged(&w);
            state.auto_scrolling = keep_scrolling;
            keep_scrolling
        };
        w.redraw();
        if keep_scrolling {
            app::repeat_timeout3(AUTO_SCROLL, handle);
        }
    });
}
