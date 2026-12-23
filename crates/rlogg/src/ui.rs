//! The main window.

use crate::dialogs;
use crate::export::{self, Lines};
use crate::find_bar::FindBar;
use crate::format;
use crate::log_view::ViewEvent;
use crate::look::{Look, LOG_FONT, UI_FONT};
use crate::menu_bar;
use crate::message::{Command, Message, Outbox, TabId};
use crate::model::Pane;
use crate::selection::Selection;
use crate::settings::{SearchOptions, SessionFile, Settings, Theme};
use crate::tab::Tab;
use fltk::app;
use fltk::dialog::{self, FileDialogAction, FileDialogOptions, FileDialogType, NativeFileChooser};
use fltk::enums::{Align, CallbackReason, CallbackTrigger, Color, Event, Font, FrameType};
use fltk::frame::Frame;
use fltk::group::{Flex, Group, Tabs, TabsOverflow, Tile};
use fltk::image::SvgImage;
use fltk::menu::{MenuButton, MenuButtonType, SysMenuBar};
use fltk::prelude::*;
use fltk::window::Window;
use rlogg_core::encoding::TextEncoding;
use rlogg_core::query::Query;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

/// Most text that is put on the clipboard at once.
const MAX_COPY: usize = 64 << 20;

const ICON: &str = include_str!("../../../assets/rlogg.svg");

/// A hint in the empty window.
const WELCOME: &str = "Drop log files here, or press Ctrl+O to open them.";

pub struct Ui {
    app: app::App,
    window: Window,
    column: Flex,
    menu: SysMenuBar,
    group: Tabs,
    welcome: Frame,
    find: FindBar,
    status: Frame,
    tabs: Vec<Tab>,
    next_id: TabId,
    look: Rc<RefCell<Look>>,
    pub settings: Settings,
    settings_path: Option<PathBuf>,
    outbox: Outbox,
    inbox: Receiver<Message>,
    /// Last result of a command, shown until the next one.
    notice: String,
    running: bool,
}

fn alert(text: &str) {
    dialog::message_title("rlogg");
    dialog::alert_default(&format::label(text));
}

/// Opens the files that the user opens with rlogg in the Finder, or drops on
/// its icon. macOS does not pass them as arguments.
#[cfg(target_os = "macos")]
fn receive_files(outbox: &Outbox) {
    use std::ffi::{c_char, CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;
    use std::sync::OnceLock;

    static OUTBOX: OnceLock<Outbox> = OnceLock::new();
    let _ = OUTBOX.set(outbox.clone());
    app::raw_open_callback(Some(|path: *const c_char| {
        // SAFETY: FLTK calls this with a C string.
        let path = OsStr::from_bytes(unsafe { CStr::from_ptr(path) }.to_bytes());
        if let Some(outbox) = OUTBOX.get() {
            outbox.send(Message::Open(vec![path.into()]));
        }
    }));
}

impl Ui {
    pub fn new(settings: Settings, settings_path: Option<PathBuf>) -> Self {
        let app = app::App::default().with_scheme(app::Scheme::Gtk);
        app::set_font_size(13);
        if cfg!(windows) {
            Font::set_font(UI_FONT, " Segoe UI");
        }
        app::set_scrollbar_size(15);
        let (outbox, inbox) = Outbox::new();
        #[cfg(target_os = "macos")]
        receive_files(&outbox);
        let look = Rc::new(RefCell::new(Look::new(&settings)));
        let screen = app::screen_work_area(0);
        let (x, y, w, h) = window_place(settings.window_size, screen);

        let mut window = Window::new(x, y, w, h, "rlogg");
        window.set_xclass("rlogg");
        window.set_icon(SvgImage::from_data(ICON).ok());
        let mut column = Flex::default_fill().column();
        column.set_margin(0);
        column.set_pad(0);
        let menu = SysMenuBar::default();
        column.fixed(&menu, if cfg!(target_os = "macos") { 0 } else { 26 });
        let mut group = Tabs::default();
        group.handle_overflow(TabsOverflow::Pulldown);
        group.clear_visible_focus();
        let sender = outbox.clone();
        group.set_callback(move |_| sender.send(Message::TabSelected));
        group.end();
        let welcome = Frame::default().with_label(WELCOME);
        let find = FindBar::new(&outbox);
        column.fixed(&find.row, 0);
        let mut status = Frame::default();
        status.set_align(Align::Inside | Align::Left | Align::Clip);
        status.set_frame(FrameType::FlatBox);
        column.fixed(&status, 22);
        column.end();
        window.end();
        window.resizable(&column);
        window.size_range(500, 300, 0, 0);

        let sender = outbox.clone();
        window.set_callback(move |_| {
            // Escape would close the window too.
            if app::event() == Event::Close {
                sender.command(Command::Quit);
            }
        });
        let sender = outbox.clone();
        window.handle(move |_, event| match event {
            Event::DndEnter | Event::DndDrag | Event::DndLeave | Event::DndRelease => true,
            Event::Paste => {
                let paths = dropped_paths(&app::event_text());
                if !paths.is_empty() {
                    sender.send(Message::Open(paths));
                }
                true
            }
            _ => false,
        });

        let mut ui = Ui {
            app,
            window,
            column,
            menu,
            group,
            welcome,
            find,
            status,
            tabs: Vec::new(),
            next_id: 0,
            look,
            settings,
            settings_path,
            outbox,
            inbox,
            notice: String::new(),
            running: true,
        };
        ui.apply_look();
        ui.show_welcome();
        ui.rebuild_menu();
        ui.window.show();
        ui
    }

    pub fn run(&mut self) {
        while self.running && self.app.wait() {
            while let Ok(message) = self.inbox.try_recv() {
                self.handle(message);
            }
        }
        self.save_settings();
        self.tabs.clear();
    }

    pub fn restore_session(&mut self) {
        let files = std::mem::take(&mut self.settings.session);
        for file in &files {
            if let Err(e) = self.open_file(file) {
                self.notice = format!("{}: {e}", file.path.display());
            }
        }
        if let Some(tab) = self.tabs.get(self.settings.active_file) {
            let group = tab.group.clone();
            let _ = self.group.set_value(&group);
        }
        self.tab_selected();
    }

    fn save_settings(&mut self) {
        self.settings.session = if self.settings.restore_session {
            let files = self.tabs.iter().map(Tab::session);
            files.filter(|f| f.path.to_str().is_some()).collect()
        } else {
            Vec::new()
        };
        self.settings.active_file = self.current_index().unwrap_or(0);
        self.settings.window_size = (self.window.w(), self.window.h());
        let Some(path) = &self.settings_path else {
            return;
        };
        if let Err(e) = self.settings.save(path) {
            alert(&format!(
                "Cannot save the settings to {}:\n{e}",
                path.display()
            ));
        }
    }

    // Tabs

    fn current_index(&self) -> Option<usize> {
        let shown = self.group.value()?.as_widget_ptr() as usize;
        (self.tabs.iter()).position(|t| t.group.as_widget_ptr() as usize == shown)
    }

    fn current(&mut self) -> Option<&mut Tab> {
        let index = self.current_index()?;
        self.tabs.get_mut(index)
    }

    fn tab(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn open_paths(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            let path = std::path::absolute(&path).unwrap_or(path);
            if let Some(tab) = self.tabs.iter().find(|t| t.doc().path() == path) {
                let group = tab.group.clone();
                let _ = self.group.set_value(&group);
                continue;
            }
            let file = SessionFile {
                path: path.clone(),
                search_options: self.settings.search,
                ..Default::default()
            };
            match self.open_file(&file) {
                Ok(()) => self.settings.remember_file(&path),
                Err(e) => alert(&format!("Cannot open {}:\n{e}", path.display())),
            }
        }
        self.tab_selected();
    }

    fn open_file(&mut self, file: &SessionFile) -> std::io::Result<()> {
        self.next_id += 1;
        let id = self.next_id;
        // The first tab makes the tab bar visible, which changes the area.
        if self.tabs.is_empty() {
            self.welcome.hide();
            self.group.show();
            self.column.recalc();
        }
        let header = 26;
        let area = (
            self.group.x(),
            self.group.y() + header,
            self.group.w(),
            self.group.h() - header,
        );
        Group::set_current(None::<&Group>);
        let tab = Tab::open(id, file, area, &self.settings, &self.look, &self.outbox);
        let mut tab = match tab {
            Ok(tab) => tab,
            Err(e) => {
                self.show_welcome();
                return Err(e);
            }
        };
        tab.search.apply_look(&self.look.borrow());
        tab.group.set_label(&tab_label(&tab.title()));
        tab.group.set_trigger(CallbackTrigger::Closed);
        let sender = self.outbox.clone();
        tab.group.set_callback(move |_| {
            if app::callback_reason() == CallbackReason::Closed {
                sender.send(Message::CloseTab(id));
            }
        });
        self.group.add(&tab.group);
        self.group.resizable(&tab.group);
        let _ = self.group.set_value(&tab.group);
        self.tabs.push(tab);
        if !file.search.is_empty() {
            self.start_search(id, false);
        }
        self.window.redraw();
        Ok(())
    }

    fn show_welcome(&mut self) {
        if self.tabs.is_empty() {
            self.group.hide();
            self.welcome.show();
            self.column.recalc();
            self.window.redraw();
        }
    }

    fn close_tab(&mut self, id: TabId) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let tab = self.tabs.remove(index);
        self.group.remove(&tab.group);
        Tile::delete(tab.group.clone());
        drop(tab);
        if let Some(next) = self.tabs.get(index.min(self.tabs.len().saturating_sub(1))) {
            let group = next.group.clone();
            let _ = self.group.set_value(&group);
        }
        self.show_welcome();
        self.tab_selected();
    }

    fn tab_selected(&mut self) {
        self.cancel_find();
        let title = match self.current() {
            Some(tab) => {
                let pane = tab.active;
                tab.view_mut(pane).take_focus();
                format!("{} - rlogg", tab.title())
            }
            None => "rlogg".into(),
        };
        self.window.set_label(&title);
        self.update_find_query();
        self.rebuild_menu();
        self.update_status();
        self.window.redraw();
    }

    // Messages

    fn handle(&mut self, message: Message) {
        match message {
            Message::Document(id) => {
                if let Some(tab) = self.tab(id) {
                    tab.document_changed();
                }
                self.update_status();
            }
            Message::View(id, pane, event) => self.view_event(id, pane, event),
            Message::Search(id) => self.start_search(id, true),
            Message::ClearSearch(id) => {
                if let Some(tab) = self.tab(id) {
                    tab.doc().clear_search();
                    tab.document_changed();
                }
            }
            Message::SearchMenu(id) => self.search_menu(id),
            Message::Filter(id, mode) => {
                if let Some(tab) = self.tab(id) {
                    tab.model.borrow_mut().set_mode(mode);
                    tab.refresh_views();
                }
            }
            Message::CloseTab(id) => self.close_tab(id),
            Message::TabSelected => self.tab_selected(),
            Message::Open(paths) => self.open_paths(paths),
            Message::FindChanged => self.update_find_query(),
            Message::Find { forward } => self.find(forward),
            Message::Found {
                serial,
                tab,
                pane,
                forward,
                result,
            } => {
                if serial == self.find.serial {
                    self.found(tab, pane, forward, result);
                }
            }
            Message::Saved(result) => {
                self.notice = match result {
                    Ok(lines) => format!("Saved {}", format::lines(lines)),
                    Err(e) => format!("Saving failed: {e}"),
                };
                self.update_status();
            }
            Message::Command(command) => self.command(command),
        }
    }

    fn view_event(&mut self, id: TabId, pane: Pane, event: ViewEvent) {
        let Some(tab) = self.tab(id) else { return };
        tab.active = pane;
        match event {
            ViewEvent::Selected => {
                // A line picked in the filtered view is shown in the main one.
                let line = tab.view(pane).selection().current_line();
                if let (Pane::Filtered, Some(line)) = (pane, line) {
                    tab.main.go_to(line);
                }
                self.notice.clear();
                self.update_status();
            }
            ViewEvent::FollowStopped => {
                tab.set_follow(false);
                self.rebuild_menu();
                self.update_status();
            }
            ViewEvent::ToggleMark => self.command(Command::ToggleMark),
            ViewEvent::Menu => self.view_menu(id, pane),
            ViewEvent::Zoom(steps) => self.command(Command::Zoom(steps)),
            ViewEvent::Command(key) => match key {
                'f' => self.command(Command::ToggleFollow),
                'm' => self.command(Command::ToggleMark),
                'n' => self.find(true),
                'N' => self.find(false),
                '[' => self.command(Command::NextMark { forward: false }),
                ']' => self.command(Command::NextMark { forward: true }),
                '/' => self.command(Command::ShowFind),
                _ => {}
            },
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Open => self.choose_files(),
            Command::CloseTab => {
                if let Some(id) = self.current().map(|t| t.id) {
                    self.close_tab(id);
                }
            }
            Command::Reload => {
                if let Some(tab) = self.current() {
                    tab.doc().reload();
                }
            }
            Command::SaveFiltered => {
                let lines = |tab: &Tab| Lines::Set(tab.model.borrow().filtered_lines());
                self.save_lines(lines);
            }
            Command::SaveSelection => self.save_lines(selected_lines),
            Command::Quit => self.running = false,
            Command::Copy => self.copy(),
            Command::SelectAll => {
                if let Some(tab) = self.current() {
                    let pane = tab.active;
                    tab.view_mut(pane).select_all();
                }
            }
            Command::GoToLine => self.go_to_line(),
            Command::ShowFind => self.show_find(),
            Command::HideFind => self.hide_find(),
            Command::FocusSearch => self.focus_search(),
            Command::ToggleFollow => {
                if let Some(tab) = self.current() {
                    tab.set_follow(!tab.main.follow());
                }
                self.rebuild_menu();
                self.update_status();
            }
            Command::ToggleMark => {
                if let Some(tab) = self.current() {
                    let lines: Vec<u64> = match selected_lines(tab) {
                        Lines::Range(range) if range.end - range.start > 10_000 => {
                            return alert("Select fewer lines to mark them.");
                        }
                        lines => lines.iter().collect(),
                    };
                    tab.model.borrow_mut().toggle_marks(&lines);
                    tab.refresh_views();
                }
            }
            Command::NextMark { forward } => {
                if let Some(tab) = self.current() {
                    let line = tab.view(tab.active).selection().current_line();
                    let from = line.unwrap_or_else(|| tab.main.top_line());
                    let mark = tab.model.borrow().next_mark(from, forward);
                    if let Some(mark) = mark {
                        tab.main.go_to(mark);
                        tab.active = Pane::Main;
                    }
                }
                self.update_status();
            }
            Command::ClearMarks => {
                if let Some(tab) = self.current() {
                    tab.model.borrow_mut().clear_marks();
                    tab.refresh_views();
                }
            }
            Command::Encoding(name) => {
                if let Some(tab) = self.current() {
                    tab.doc()
                        .set_encoding(name.and_then(TextEncoding::from_name));
                }
                self.rebuild_menu();
            }
            Command::LineNumbers => {
                self.settings.line_numbers ^= true;
                self.settings_changed();
            }
            Command::HideAnsi => {
                self.settings.hide_ansi ^= true;
                self.settings_changed();
            }
            Command::DarkTheme => {
                self.settings.theme = match self.settings.theme {
                    Theme::Light => Theme::Dark,
                    Theme::Dark => Theme::Light,
                };
                self.settings_changed();
            }
            Command::Zoom(steps) => {
                let size = match steps {
                    0 => Settings::default().font_size,
                    steps => self.settings.font_size + steps,
                };
                self.settings.font_size = size.clamp(6, 72);
                self.settings_changed();
            }
            Command::NextTab { forward } => {
                let count = self.tabs.len();
                if let Some(index) = self.current_index() {
                    let step = if forward { 1 } else { count - 1 };
                    let group = self.tabs[(index + step) % count].group.clone();
                    let _ = self.group.set_value(&group);
                    self.tab_selected();
                }
            }
            Command::Highlighters => {
                if let Some(rules) = dialogs::highlighters(&self.settings.highlighters) {
                    self.settings.highlighters = rules;
                    self.settings_changed();
                }
            }
            Command::Preferences => {
                if let Some(settings) = dialogs::preferences(&self.settings) {
                    self.settings = settings;
                    self.settings_changed();
                }
            }
            Command::Licences => dialogs::licences(),
            Command::About => {
                dialog::message_title("About rlogg");
                dialog::message_default(&format!(
                    "rlogg {}\n\n\
                     A fast explorer for very large log files.\n\n\
                     Copyright (C) 2026 rlogg contributors\n\
                     Free software under the GNU General Public License, version 3,\n\
                     without any warranty. See Help > Licences.\n\n\
                     Based in part on the work of the FLTK project (https://www.fltk.org).",
                    env!("CARGO_PKG_VERSION")
                ));
            }
        }
    }

    // Appearance

    /// Applies changed settings to everything that is on screen.
    pub fn settings_changed(&mut self) {
        *self.look.borrow_mut() = Look::new(&self.settings);
        self.apply_look();
        self.rebuild_menu();
        self.window.redraw();
    }

    fn apply_look(&mut self) {
        Font::set_font(LOG_FONT, &font_name(&self.settings.font));
        self.look.borrow_mut().choose_fonts();
        let look = self.look.borrow();
        let p = look.palette;
        let set = |f: fn(u8, u8, u8), color: Color| {
            let (r, g, b) = color.to_rgb();
            f(r, g, b);
        };
        set(app::background, p.panel);
        set(app::background2, p.field);
        set(app::foreground, p.text);
        set(app::set_selection_color, p.mark);
        self.status.set_color(p.gutter);
        self.status.set_label_color(p.text);
        self.welcome.set_label_color(p.gutter_text);
        self.find.input.set_cursor_color(p.text);
        self.find.regex.set_selection_color(p.selection);
        self.find.case.set_selection_color(p.selection);
        for tab in &mut self.tabs {
            tab.search.apply_look(&look);
            tab.refresh_views();
        }
    }

    fn update_status(&mut self) {
        let notice = self.notice.clone();
        let Some(tab) = self.current() else {
            self.status.set_label(&format::label(&notice));
            return;
        };
        let status = tab.model.borrow().status.clone();
        let mut parts = vec![tab.doc().path().display().to_string()];
        if let Some(error) = &status.error {
            parts.push(format!("Error: {error}"));
        }
        if status.loading {
            let done = format::percent(status.indexed, status.file_size);
            parts.push(format!("Loading {done}%"));
        }
        parts.push(format::size(status.file_size));
        parts.push(format::lines(status.line_count));
        parts.push(status.encoding.name().to_owned());
        if tab.main.follow() {
            parts.push("Following".into());
        }
        if let Some(lines) = tab.view(tab.active).selection().lines() {
            let (first, last) = (lines.start() + 1, lines.end() + 1);
            parts.push(if first == last {
                format!("Line {}", format::count(first))
            } else {
                format!("Lines {}-{}", format::count(first), format::count(last))
            });
        }
        if !notice.is_empty() {
            parts.push(notice);
        }
        let text = format!(" {}", format::label(&parts.join("   |   ")));
        if self.status.label() != text {
            self.status.set_label(&text);
        }
    }

    // Menus

    fn rebuild_menu(&mut self) {
        let tab = self.current();
        let follow = tab.as_ref().is_some_and(|t| t.main.follow());
        let encoding = tab.and_then(|t| t.doc().chosen_encoding());
        menu_bar::fill(
            &mut self.menu,
            &self.settings,
            follow,
            encoding,
            &self.outbox,
        );
    }

    /// The context menu of a view.
    fn view_menu(&mut self, id: TabId, pane: Pane) {
        let Some(tab) = self.tab(id) else { return };
        let text = selected_text(tab);
        let mut labels = vec!["Copy", "Mark or unmark"];
        if text.is_some() {
            labels.extend(["Search for this", "Also search for this", "Find next"]);
        }
        labels.push("Save selected lines...");
        let Some(chosen) = popup(&labels) else {
            return;
        };
        match (chosen, text) {
            (0, _) => self.command(Command::Copy),
            (1, _) => self.command(Command::ToggleMark),
            (2, Some(text)) => self.search_for(id, &text, false),
            (3, Some(text)) => self.search_for(id, &text, true),
            (4, Some(text)) => {
                self.show_find();
                self.find.input.set_value(&text);
                self.find.regex.set_value(false);
                self.update_find_query();
                self.find(true);
                if let Some(tab) = self.tab(id) {
                    tab.view_mut(pane).take_focus();
                }
            }
            _ => self.command(Command::SaveSelection),
        }
    }

    /// Searches for plain text, optionally in addition to the current pattern.
    fn search_for(&mut self, id: TabId, text: &str, add: bool) {
        let Some(tab) = self.tab(id) else { return };
        let mut options = tab.search.options();
        let current = tab.search.input.value();
        let pattern = if add && !current.is_empty() {
            let quote = |t: &str| format!("\"{}\"", t.replace('"', "\\\""));
            let escape = |t: &str| {
                if options.regex {
                    escape_regex(t)
                } else {
                    t.to_owned()
                }
            };
            let current = if options.boolean {
                current
            } else {
                quote(&current)
            };
            options.boolean = true;
            format!("{current} or {}", quote(&escape(text)))
        } else {
            options.regex = false;
            options.boolean = false;
            text.to_owned()
        };
        options.inverse = false;
        tab.search.set(&pattern, options);
        self.start_search(id, true);
    }

    fn search_menu(&mut self, id: TabId) {
        const SAVE: &str = "Save this search...";
        let saved = self.settings.saved_searches.clone();
        let history = self.settings.search_history.clone();
        let mut items: Vec<String> = saved
            .iter()
            .map(|s| format!("\u{2605} {}", s.name))
            .collect();
        items.extend(history.iter().take(20).cloned());
        items.push(SAVE.into());
        if !saved.is_empty() {
            items.push("Delete a saved search...".into());
        }
        let Some(chosen) = popup(&items) else {
            return;
        };
        let Some(tab) = self.tab(id) else { return };
        if let Some(search) = saved.get(chosen) {
            tab.search.set(&search.pattern, search.options);
            self.start_search(id, true);
        } else if items[chosen] == SAVE && chosen >= saved.len() + history.len().min(20) {
            let pattern = tab.search.input.value();
            let options = tab.search.options();
            if pattern.is_empty() {
                return alert("Enter a pattern first.");
            }
            dialog::message_title("Save search");
            let name = dialog::input_default("Name of the search:", &pattern);
            let Some(name) = name.filter(|n| !n.trim().is_empty()) else {
                return;
            };
            self.settings.saved_searches.retain(|s| s.name != name);
            self.settings
                .saved_searches
                .push(crate::settings::SavedSearch {
                    name,
                    pattern,
                    options,
                });
        } else if chosen == items.len() - 1 {
            let names: Vec<&str> = saved.iter().map(|s| s.name.as_str()).collect();
            if let Some(chosen) = popup(&names) {
                self.settings.saved_searches.remove(chosen);
            }
        } else {
            let options = tab.search.options();
            tab.search.set(&history[chosen - saved.len()], options);
            self.start_search(id, true);
        }
    }

    // Searching

    fn start_search(&mut self, id: TabId, by_user: bool) {
        let Some(tab) = self.tab(id) else { return };
        let pattern = tab.search.input.value();
        let options = tab.search.options();
        if pattern.is_empty() {
            tab.doc().clear_search();
            tab.document_changed();
            return;
        }
        match options.compile(&pattern) {
            Ok(query) => {
                tab.doc().start_search(Arc::new(query));
                tab.document_changed();
                if by_user {
                    self.settings.remember_search(&pattern);
                    self.settings.search = options;
                }
            }
            Err(e) if by_user => alert(&format!("Cannot search for this:\n{e}")),
            Err(e) => self.notice = e.to_string(),
        }
    }

    fn focus_search(&mut self) {
        if let Some(tab) = self.current() {
            if let Some(text) = selected_text(tab) {
                let mut options = tab.search.options();
                (options.regex, options.boolean) = (false, false);
                tab.search.set(&text, options);
            }
            let mut input = tab.search.input.clone();
            let _ = input.take_focus();
            let _ = input.set_position(0);
            let _ = input.set_mark(input.value().len() as i32);
        }
    }

    // Quick find

    fn show_find(&mut self) {
        if let Some(text) = self.current().and_then(|t| selected_text(t)) {
            self.find.input.set_value(&text);
            self.find.regex.set_value(false);
        }
        let row = self.find.row.clone();
        self.column.fixed(&row, 30);
        self.find.row.show();
        self.column.recalc();
        let _ = self.find.input.take_focus();
        let _ = self.find.input.set_position(0);
        let end = self.find.input.value().len() as i32;
        let _ = self.find.input.set_mark(end);
        self.update_find_query();
        self.window.redraw();
    }

    fn hide_find(&mut self) {
        self.cancel_find();
        let row = self.find.row.clone();
        self.column.fixed(&row, 0);
        self.find.row.hide();
        self.column.recalc();
        for tab in &mut self.tabs {
            tab.model.borrow_mut().find = None;
            tab.refresh_views();
        }
        if let Some(tab) = self.current() {
            let pane = tab.active;
            tab.view_mut(pane).take_focus();
        }
        self.window.redraw();
    }

    fn cancel_find(&mut self) {
        self.find.cancel.store(true, Ordering::Relaxed);
        self.find.serial += 1;
        self.find.result.set_label("");
    }

    /// Highlights what is typed in the find bar.
    fn update_find_query(&mut self) {
        self.cancel_find();
        let pattern = self.find.input.value();
        let mut query = None;
        if self.find.row.visible() && !pattern.is_empty() {
            let options = SearchOptions {
                case_sensitive: self.find.case.value(),
                regex: self.find.regex.value(),
                boolean: false,
                inverse: false,
            };
            match options.compile(&pattern) {
                Ok(q) => query = Some(Arc::new(q)),
                Err(e) => {
                    let text = e.to_string();
                    let last = text.lines().last().unwrap_or_default();
                    self.find.result.set_label(&format::label(last));
                }
            }
        }
        if let Some(tab) = self.current() {
            tab.model.borrow_mut().find = query;
            tab.refresh_views();
        }
    }

    fn find(&mut self, forward: bool) {
        if !self.find.row.visible() {
            return self.show_find();
        }
        self.cancel_find();
        let (serial, cancel) = (self.find.serial, Arc::new(AtomicBool::new(false)));
        self.find.cancel = cancel.clone();
        let outbox = self.outbox.clone();
        let Some(tab) = self.current() else { return };
        let model = tab.model.borrow();
        let Some(query) = model.find.clone() else {
            return;
        };
        let (doc, pane, id) = (model.doc.clone(), tab.active, tab.id);

        // First look at the rest of the current line.
        let selection = tab.view(pane).selection().clone();
        let current = selection.current_line();
        if let Selection::Text { line, bytes } = &selection {
            let spans = spans_in_line(&doc, &query, *line);
            let next = if forward {
                spans.into_iter().find(|s| s.start >= bytes.end)
            } else {
                spans.into_iter().rfind(|s| s.end <= bytes.start)
            };
            if let Some(span) = next {
                let line = *line;
                drop(model);
                tab.view_mut(pane).go_to_text(line, span);
                return self.show_found_line(id, pane);
            }
        }
        let top = tab.view(pane).top_line();
        let last = model.status.line_count.saturating_sub(1);
        let whole_line = matches!(selection, Selection::Lines { .. });
        let from = match (current, forward) {
            (None, true) => top,
            // Start with the selected line itself, not after it.
            (Some(line), true) if whole_line => line,
            (Some(line), true) if line >= last => 0,
            (Some(line), true) => line + 1,
            (Some(line), false) => line.checked_sub(1).unwrap_or(last),
            (None, false) => top.checked_sub(1).unwrap_or(last),
        };
        let filter = (pane == Pane::Filtered).then(|| model.filtered_lines());
        drop(model);
        self.find.result.set_label("Searching...");
        std::thread::spawn(move || {
            let accept = |line| filter.as_ref().is_none_or(|f| f.contains(line));
            let result = doc.find(&query, from, forward, accept, &cancel);
            if !cancel.load(Ordering::Relaxed) {
                outbox.send(Message::Found {
                    serial,
                    tab: id,
                    pane,
                    forward,
                    result: result.map_err(|e| e.to_string()),
                });
            }
        });
    }

    fn found(&mut self, id: TabId, pane: Pane, forward: bool, result: Result<Option<u64>, String>) {
        let line = match result {
            Ok(Some(line)) => line,
            Ok(None) => return self.find.result.set_label("Not found"),
            Err(e) => return self.find.result.set_label(&format::label(&e)),
        };
        self.find.result.set_label("");
        let Some(tab) = self.tab(id) else { return };
        let (doc, query) = (tab.doc(), tab.model.borrow().find.clone());
        let Some(query) = query else { return };
        let spans = spans_in_line(&doc, &query, line);
        let span = if forward { spans.first() } else { spans.last() };
        match span {
            Some(span) => tab.view_mut(pane).go_to_text(line, span.clone()),
            // The match lies in the part that is not displayed.
            None => tab.view_mut(pane).go_to(line),
        }
        self.show_found_line(id, pane);
    }

    fn show_found_line(&mut self, id: TabId, pane: Pane) {
        if let Some(tab) = self.tab(id) {
            let line = tab.view(pane).selection().current_line();
            if let (Pane::Filtered, Some(line)) = (pane, line) {
                tab.main.go_to(line);
            }
        }
        self.update_status();
    }

    // Other commands

    fn go_to_line(&mut self) {
        let Some(count) = self.current().map(|t| t.model.borrow().status.line_count) else {
            return;
        };
        dialog::message_title("Go to line");
        let prompt = format!("Line number (1 to {}):", format::count(count));
        let Some(answer) = dialog::input_default(&prompt, "") else {
            return;
        };
        let digits = answer.replace([',', ' '], "");
        match digits.parse::<u64>() {
            Ok(number) if number > 0 => {
                if let Some(tab) = self.current() {
                    tab.main.go_to((number - 1).min(count.saturating_sub(1)));
                    tab.main.take_focus();
                    tab.active = Pane::Main;
                }
                self.update_status();
            }
            _ => alert("Enter a line number."),
        }
    }

    fn choose_files(&mut self) {
        let mut chooser = NativeFileChooser::new(FileDialogType::BrowseMultiFile);
        chooser.set_title("Open log files");
        chooser.set_filter("Log files\t*.{log,txt,out,gz,bz2,xz,zst}\n");
        if let Some(dir) = self.current().and_then(|t| parent_of(&t.doc())) {
            let _ = chooser.set_directory(&dir);
        }
        if matches!(chooser.try_show(), Ok(FileDialogAction::Success)) {
            self.open_paths(chooser.filenames());
        }
    }

    fn save_lines(&mut self, lines: impl Fn(&Tab) -> Lines) {
        let outbox = self.outbox.clone();
        let Some(tab) = self.current() else { return };
        let (doc, lines) = (tab.doc(), lines(tab));
        if lines.is_empty() {
            return alert("There are no lines to save.");
        }
        let mut chooser = NativeFileChooser::new(FileDialogType::BrowseSaveFile);
        chooser.set_title(&format!("Save {}", format::lines(lines.len())));
        chooser.set_option(FileDialogOptions::SaveAsConfirm | FileDialogOptions::NewFolder);
        if let Some(dir) = parent_of(&doc) {
            let _ = chooser.set_directory(&dir);
        }
        if !matches!(chooser.try_show(), Ok(FileDialogAction::Success)) {
            return;
        }
        let path = chooser.filename();
        if path.as_os_str().is_empty() {
            return;
        }
        self.notice = "Saving...".into();
        self.update_status();
        std::thread::spawn(move || {
            let result = export::save(&doc, lines, &path);
            outbox.send(Message::Saved(result.map_err(|e| e.to_string())));
        });
    }

    fn copy(&mut self) {
        let Some(tab) = self.current() else { return };
        if let Some(text) = selected_text(tab) {
            app::copy(&text);
            return;
        }
        let lines = selected_lines(tab);
        match export::to_text(&tab.doc(), lines, MAX_COPY) {
            Ok(Some(text)) => app::copy(&text),
            Ok(None) => alert(&format!(
                "The selection is larger than {}.\nUse \"Save selected lines\" instead.",
                format::size(MAX_COPY as u64)
            )),
            Err(e) => alert(&format!("Cannot read the lines:\n{e}")),
        }
    }
}

/// Shows a menu at the mouse and returns the index of the chosen item.
fn popup<S: AsRef<str>>(labels: &[S]) -> Option<usize> {
    let (x, y) = app::event_coords();
    Group::set_current(None::<&Group>);
    let mut menu = MenuButton::new(x, y, 0, 0, None).with_type(MenuButtonType::Popup3);
    for label in labels {
        let short: String = label.as_ref().chars().take(80).collect();
        menu.add_choice(&format::menu_label(&short));
    }
    let chosen = menu.popup().map(|_| menu.value() as usize);
    MenuButton::delete(menu);
    chosen
}

/// The lines selected in the active view.
fn selected_lines(tab: &Tab) -> Lines {
    let Some(range) = tab.view(tab.active).selection().lines() else {
        return Lines::Range(0..0);
    };
    let range = *range.start()..range.end() + 1;
    match tab.active {
        Pane::Main => Lines::Range(range),
        Pane::Filtered => {
            let shown = tab.model.borrow().filtered_lines();
            let lines = shown.iter_from(range.start);
            Lines::Set(lines.take_while(|l| *l < range.end).collect())
        }
    }
}

/// The selected part of a line, if only a part is selected.
fn selected_text(tab: &Tab) -> Option<String> {
    let selection = tab.view(tab.active).selection().clone();
    let Selection::Text { line, bytes } = selection else {
        return None;
    };
    let lines = tab.doc().read_lines([line], usize::MAX).ok()?;
    Some(lines.first()?.text.get(bytes)?.to_owned())
}

fn spans_in_line(
    doc: &rlogg_core::document::Document,
    query: &Query,
    line: u64,
) -> Vec<std::ops::Range<usize>> {
    let lines = doc.read_lines([line], crate::log_view::DISPLAY_CAP);
    let line = lines.ok().and_then(|mut l| l.pop());
    line.map_or(Vec::new(), |l| query.spans(&l.text))
}

fn escape_regex(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for c in text.chars() {
        if r"\.+*?()|[]{}^$#&-~".contains(c) {
            result.push('\\');
        }
        result.push(c);
    }
    result
}

fn parent_of(doc: &rlogg_core::document::Document) -> Option<PathBuf> {
    doc.path().parent().map(Path::to_owned)
}

fn tab_label(title: &str) -> String {
    let mut short: String = title.chars().take(40).collect();
    if short.len() < title.len() {
        short.push('\u{2026}');
    }
    format::label(&short)
}

/// Centres a window of the wanted size on the screen, or makes it smaller if it
/// does not fit. The size does not include the title bar.
fn window_place((w, h): (i32, i32), screen: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    const TITLE_BAR: i32 = 32;
    let (left, top, width, height) = screen;
    let (top, height) = (top + TITLE_BAR, height - TITLE_BAR);
    let (w, h) = (w.min(width).max(500), h.min(height).max(300));
    let (x, y) = (left + (width - w) / 2, top + (height - h) / 2);
    (x.max(left), y.max(top), w, h)
}

/// The font in the notation of FLTK's font table: except on macOS, the first
/// character stands for the style, and a space means regular.
fn font_name(chosen: &str) -> String {
    let default = if cfg!(windows) {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        "Menlo-Regular"
    } else {
        "monospace"
    };
    let name = if chosen.is_empty() { default } else { chosen };
    if cfg!(target_os = "macos") {
        name.to_owned()
    } else {
        format!(" {name}")
    }
}

/// Paths from text that was dropped on the window: one path or URL per line.
fn dropped_paths(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| match line.strip_prefix("file://") {
            Some(url) => PathBuf::from(decode_url(url)),
            None => PathBuf::from(line),
        })
        .filter(|path| path.is_file())
        .collect()
}

fn decode_url(url: &str) -> String {
    let bytes = url.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| url.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        result.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&result).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escaped_text_matches_itself() {
        let text = r"a.b*c [1] (x|y) {2} ^$ \d + - ~ & #";
        let query = SearchOptions::default().compile(&escape_regex(text));
        assert_eq!(query.unwrap().spans(text), vec![0..text.len()]);
    }

    #[test]
    fn windows_fit_on_the_screen() {
        let large = (0, 0, 1920, 1040);
        assert_eq!(window_place((1100, 750), large), (410, 161, 1100, 750));
        let small = (0, 40, 1024, 728);
        assert_eq!(window_place((1100, 750), small), (0, 72, 1024, 696));
        assert_eq!(window_place((10, 10), small), (262, 270, 500, 300));
    }

    #[test]
    fn urls() {
        assert_eq!(decode_url("/a%20b/%E9%8C%AF.log"), "/a b/錯.log");
        assert_eq!(decode_url("/100%/x%4"), "/100%/x%4");
    }

    #[test]
    fn only_existing_files_can_be_dropped() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let path = file.path().to_str().unwrap();
        let text = format!("file://{path}\r\nsome text\n{path}\n");
        assert_eq!(dropped_paths(&text), [file.path(), file.path()]);
    }
}
