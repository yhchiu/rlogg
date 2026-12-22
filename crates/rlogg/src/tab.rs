//! One open document: the main view, the search bar and the filtered view.

use crate::format;
use crate::log_view::LogView;
use crate::look::Look;
use crate::message::{Message, Outbox, TabId};
use crate::model::{FilterMode, Model, Pane};
use crate::settings::{SearchOptions, SessionFile, Settings};
use fltk::button::{Button, ToggleButton};
use fltk::enums::{Align, CallbackTrigger, Event, FrameType, Key};
use fltk::frame::Frame;
use fltk::group::{Flex, Tile};
use fltk::input::Input;
use fltk::menu::Choice;
use fltk::prelude::*;
use rlogg_core::document::{Document, Options};
use rlogg_core::encoding::TextEncoding;
use rlogg_core::lines::LineSet;
use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const SEARCH_BAR: i32 = 30;

const FILTER_MODES: [(&str, FilterMode); 3] = [
    ("Matches and marks", FilterMode::MatchesAndMarks),
    ("Matches", FilterMode::Matches),
    ("Marks", FilterMode::Marks),
];

pub struct SearchBar {
    pub input: Input,
    regex: ToggleButton,
    case: ToggleButton,
    boolean: ToggleButton,
    inverse: ToggleButton,
    result: Frame,
}

pub struct Tab {
    pub id: TabId,
    pub group: Tile,
    pub model: Rc<RefCell<Model>>,
    pub main: LogView,
    pub filtered: LogView,
    pub search: SearchBar,
    /// The view that was used last. Commands apply to it.
    pub active: Pane,
    /// Set while a `Message::Document` is on its way.
    notified: Arc<AtomicBool>,
    /// Line to scroll to once it has been indexed.
    pending_top: Option<u64>,
}

impl Tab {
    /// Opens a file in the area `(x, y, w, h)`. The caller adds `group` to the
    /// window.
    pub fn open(
        id: TabId,
        file: &SessionFile,
        (x, y, w, h): (i32, i32, i32, i32),
        settings: &Settings,
        look: &Rc<RefCell<Look>>,
        outbox: &Outbox,
    ) -> io::Result<Self> {
        let notified = Arc::new(AtomicBool::new(false));
        let options = Options {
            poll: Duration::from_millis(settings.poll_ms),
            threads: match settings.search_threads {
                0 => Options::default().threads,
                n => n,
            },
        };
        let (flag, sender) = (notified.clone(), outbox.clone());
        let doc = Document::open(&file.path, options, move || {
            // One message is enough, however far the main loop is behind.
            if !flag.swap(true, Ordering::AcqRel) {
                sender.send(Message::Document(id));
            }
        })?;
        if let Some(encoding) = TextEncoding::from_name(&file.encoding) {
            doc.set_encoding(Some(encoding));
        }
        let marks: LineSet = file.marks.iter().copied().collect();
        let model = Rc::new(RefCell::new(Model::new(Arc::new(doc), marks)));

        let main_h = h * 2 / 3;
        let mut group = Tile::new(x, y, w, h, None);
        let view = |pane| {
            let sender = outbox.clone();
            let emit = move |event| sender.send(Message::View(id, pane, event));
            LogView::new(pane, model.clone(), look.clone(), emit)
        };
        let main = view(Pane::Main);
        main.widget().clone().resize(x, y, w, main_h);
        let mut bottom = Flex::new(x, y + main_h, w, h - main_h, None).column();
        bottom.set_margin(0);
        bottom.set_pad(0);
        let (search, row) = SearchBar::new(id, outbox);
        bottom.fixed(&row, SEARCH_BAR);
        let filtered = view(Pane::Filtered);
        bottom.end();
        group.size_range_by_child(main.widget(), 100, 60, i32::MAX, i32::MAX);
        group.size_range_by_child(&bottom, 100, SEARCH_BAR + 20, i32::MAX, i32::MAX);
        group.end();
        search.set(&file.search, file.search_options);

        let mut tab = Tab {
            id,
            group,
            model,
            main,
            filtered,
            search,
            active: Pane::Main,
            notified,
            pending_top: (file.top_line > 0 && !file.follow).then_some(file.top_line),
        };
        tab.set_follow(file.follow);
        Ok(tab)
    }

    /// Keeps both views at their end while the file grows, or stops doing so.
    pub fn set_follow(&mut self, follow: bool) {
        self.main.set_follow(follow);
        self.filtered.set_follow(follow);
    }

    pub fn doc(&self) -> Arc<Document> {
        self.model.borrow().doc.clone()
    }

    pub fn view(&self, pane: Pane) -> &LogView {
        match pane {
            Pane::Main => &self.main,
            Pane::Filtered => &self.filtered,
        }
    }

    pub fn view_mut(&mut self, pane: Pane) -> &mut LogView {
        match pane {
            Pane::Main => &mut self.main,
            Pane::Filtered => &mut self.filtered,
        }
    }

    pub fn title(&self) -> String {
        let doc = self.doc();
        let path = doc.path();
        let name = path.file_name().unwrap_or(path.as_os_str());
        name.to_string_lossy().into_owned()
    }

    /// Shows what background threads have done.
    pub fn document_changed(&mut self) {
        self.notified.store(false, Ordering::Release);
        self.model.borrow_mut().refresh();
        self.refresh_views();
        if let Some(line) = self.pending_top {
            let status = self.model.borrow().status.clone();
            if status.line_count > line || !status.loading {
                self.pending_top = None;
                self.main.set_top_line(line);
            }
        }
        let text = self.search_summary();
        self.search.show_result(&text);
    }

    pub fn refresh_views(&mut self) {
        self.main.refresh();
        self.filtered.refresh();
    }

    fn search_summary(&self) -> String {
        let model = self.model.borrow();
        let Some(search) = model.search() else {
            return String::new();
        };
        if let Some(error) = search.error() {
            return error;
        }
        let found = search.matches().len();
        let noun = if found == 1 { "match" } else { "matches" };
        let mut text = format!("{} {noun}", format::count(found));
        if search.is_running() {
            let done = format::percent(search.searched(), model.status.file_size);
            text.push_str(&format!(" ({done}%)"));
        }
        text
    }

    /// Everything needed to open the file again in the next session.
    pub fn session(&self) -> SessionFile {
        let model = self.model.borrow();
        SessionFile {
            path: model.doc.path().to_owned(),
            top_line: self.pending_top.unwrap_or_else(|| self.main.top_line()),
            follow: self.main.follow(),
            encoding: (model.doc.chosen_encoding()).map_or(String::new(), |e| e.name().into()),
            search: match model.search() {
                Some(_) => self.search.input.value(),
                None => String::new(),
            },
            marks: model.marks().iter().collect(),
            search_options: self.search.options(),
        }
    }
}

fn toggle(label: &str, tooltip: &str) -> ToggleButton {
    let mut button = ToggleButton::default().with_label(label);
    button.set_tooltip(tooltip);
    button.clear_visible_focus();
    button
}

fn button(label: &str, tooltip: &str, action: impl Fn() + 'static) -> Button {
    let mut button = Button::default().with_label(label);
    button.set_tooltip(tooltip);
    button.clear_visible_focus();
    button.set_callback(move |_| action());
    button
}

impl SearchBar {
    fn new(id: TabId, outbox: &Outbox) -> (Self, Flex) {
        let send = |message: Message| {
            let outbox = outbox.clone();
            move || outbox.send(message.clone())
        };
        let mut row = Flex::default().row();
        row.set_margin(3);
        row.set_pad(3);
        let mut input = Input::default();
        input.set_tooltip("Pattern to search for. Press Enter to start.");
        input.set_trigger(CallbackTrigger::EnterKeyAlways);
        let search = send(Message::Search(id));
        input.set_callback(move |_| search());
        let history = button(
            "@-42>",
            "Earlier and saved searches",
            send(Message::SearchMenu(id)),
        );
        let regex = toggle(".*", "Regular expression");
        let case = toggle("Aa", "Match case");
        let boolean = toggle(
            "&&|",
            "Combine quoted patterns with and, or, not:\n\"open\" and not (\"eth0\" or \"eth1\")",
        );
        let inverse = toggle("!", "Show the lines that do not match");
        let go = button("Search", "Start the search", send(Message::Search(id)));
        let clear = button(
            "Clear",
            "Remove the results",
            send(Message::ClearSearch(id)),
        );
        let mut mode = Choice::default();
        mode.set_tooltip("What the list below shows");
        for (label, _) in FILTER_MODES {
            mode.add_choice(label);
        }
        mode.set_value(0);
        mode.clear_visible_focus();
        let sender = outbox.clone();
        mode.set_callback(move |choice| {
            let index = choice.value().max(0) as usize;
            sender.send(Message::Filter(id, FILTER_MODES[index].1));
        });
        let mut result = Frame::default();
        result.set_align(Align::Inside | Align::Left | Align::Clip);
        for (widget, width) in [
            (history.as_base_widget(), 24),
            (regex.as_base_widget(), 30),
            (case.as_base_widget(), 30),
            (boolean.as_base_widget(), 30),
            (inverse.as_base_widget(), 30),
            (go.as_base_widget(), 62),
            (clear.as_base_widget(), 52),
            (mode.as_base_widget(), 158),
            (result.as_base_widget(), 200),
        ] {
            row.fixed(&widget, width);
        }
        row.end();
        // Escape leaves the text field.
        let sender = outbox.clone();
        input.handle(move |_, event| {
            let escape = event == Event::KeyDown && fltk::app::event_key() == Key::Escape;
            if escape {
                sender.send(Message::View(
                    id,
                    Pane::Main,
                    crate::log_view::ViewEvent::Selected,
                ));
                sender.command(crate::message::Command::HideFind);
            }
            escape
        });
        let bar = SearchBar {
            input,
            regex,
            case,
            boolean,
            inverse,
            result,
        };
        (bar, row)
    }

    pub fn options(&self) -> SearchOptions {
        SearchOptions {
            case_sensitive: self.case.value(),
            regex: self.regex.value(),
            boolean: self.boolean.value(),
            inverse: self.inverse.value(),
        }
    }

    pub fn set(&self, pattern: &str, options: SearchOptions) {
        self.input.clone().set_value(pattern);
        self.case.clone().set_value(options.case_sensitive);
        self.regex.clone().set_value(options.regex);
        self.boolean.clone().set_value(options.boolean);
        self.inverse.clone().set_value(options.inverse);
    }

    pub fn show_result(&mut self, text: &str) {
        let text = format::label(text);
        if self.result.label() != text {
            self.result.set_label(&text);
            self.result.set_tooltip(&text);
        }
    }

    /// The fields that take their colours from the theme.
    pub fn apply_look(&mut self, look: &Look) {
        // The wide font has all characters that the log font has.
        self.input.set_text_font(look.wide_font);
        self.input.set_cursor_color(look.palette.text);
        let toggles = [&self.regex, &self.case, &self.boolean, &self.inverse];
        for toggle in toggles {
            toggle.clone().set_selection_color(look.palette.selection);
        }
        self.result.set_frame(FrameType::FlatBox);
        self.result.set_color(look.palette.panel);
    }
}
