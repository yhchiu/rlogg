//! Windows for the preferences and the highlighters.

use crate::format;
use crate::look;
use crate::settings::{Highlighter, Settings, Theme};
use fltk::app;
use fltk::browser::HoldBrowser;
use fltk::button::{Button, CheckButton, ReturnButton};
use fltk::dialog;
use fltk::enums::{Align, CallbackTrigger, Color, Font};
use fltk::frame::Frame;
use fltk::group::{Flex, Group};
use fltk::input::Input;
use fltk::menu::Choice;
use fltk::misc::{InputChoice, Spinner};
use fltk::prelude::*;
use fltk::text::{TextBuffer, TextDisplay};
use fltk::window::Window;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const ROW: i32 = 28;

const LICENCE: &str = include_str!("../../../LICENSE");
const NOTICES: &str = include_str!("../../../NOTICES.txt");

/// Opens a window, builds its content and waits until it is closed.
///
/// `build` returns a function that reads what the user entered. It is called
/// only if the user accepts, and before the widgets are deleted.
fn run<T, R: FnOnce() -> T>(
    title: &str,
    (w, h): (i32, i32),
    build: impl FnOnce(&mut Flex) -> R,
) -> Option<T> {
    Group::set_current(None::<&Group>);
    let mut window = Window::default()
        .with_size(w, h)
        .with_label(title)
        .center_screen();
    let mut column = Flex::default_fill().column();
    column.set_margin(12);
    column.set_pad(6);
    let read = build(&mut column);

    let mut buttons = Flex::default().row();
    buttons.set_pad(8);
    Frame::default();
    let mut ok = ReturnButton::default().with_label("OK");
    let mut cancel = Button::default().with_label("Cancel");
    buttons.fixed(&ok, 90);
    buttons.fixed(&cancel, 90);
    buttons.end();
    column.fixed(&buttons, ROW);
    column.end();
    window.end();
    window.make_modal(true);

    let accepted = Rc::new(Cell::new(false));
    let (result, mut shown) = (accepted.clone(), window.clone());
    ok.set_callback(move |_| {
        result.set(true);
        shown.hide();
    });
    let mut shown = window.clone();
    cancel.set_callback(move |_| shown.hide());
    window.show();
    while window.shown() {
        app::wait();
    }
    let entered = accepted.get().then(read);
    Window::delete(window);
    entered
}

/// Shows the licences of rlogg and of the libraries in it.
pub fn licences() {
    Group::set_current(None::<&Group>);
    let mut window = Window::default()
        .with_size(660, 520)
        .with_label("Licences")
        .center_screen();
    let mut column = Flex::default_fill().column();
    column.set_margin(12);
    column.set_pad(8);
    let mut buffer = TextBuffer::default();
    buffer.set_text(&format!(
        "rlogg is free software under the GNU General Public License, version 3.\n\
         The licences of the libraries in it follow after that one.\n\n{LICENCE}\n{NOTICES}"
    ));
    let mut text = TextDisplay::default();
    text.set_text_font(Font::Courier);
    text.set_text_size(12);
    text.set_buffer(buffer);
    let mut close = Button::default().with_label("Close");
    column.fixed(&close, ROW);
    column.end();
    window.end();
    window.resizable(&column);
    window.make_modal(true);

    let mut shown = window.clone();
    close.set_callback(move |_| shown.hide());
    window.show();
    while window.shown() {
        app::wait();
    }
    Window::delete(window);
}

/// Adds a row with a label on the left.
fn labelled<W: WidgetExt>(column: &mut Flex, label: &str, make: impl FnOnce() -> W) -> W {
    let mut row = Flex::default().row();
    let mut text = Frame::default().with_label(label);
    text.set_align(Align::Inside | Align::Left);
    row.fixed(&text, 190);
    let widget = make();
    row.end();
    column.fixed(&row, ROW);
    widget
}

fn check(column: &mut Flex, label: &str, value: bool) -> CheckButton {
    let mut button = CheckButton::default().with_label(label);
    button.set_value(value);
    column.fixed(&button, 22);
    button
}

fn spinner(range: (f64, f64), step: f64, value: f64) -> Spinner {
    let mut spinner = Spinner::default();
    spinner.set_range(range.0, range.1);
    spinner.set_step(step);
    spinner.set_value(value);
    spinner
}

/// Lets the user edit the preferences. Returns `None` if nothing changes.
pub fn preferences(settings: &Settings) -> Option<Settings> {
    const DEFAULT_FONT: &str = "(default)";
    let new = run("Preferences", (470, 370), |column| {
        let font = labelled(column, "Font (monospaced)", InputChoice::default);
        font.clone().add(&format::menu_label(DEFAULT_FONT));
        for name in font_names() {
            font.clone().add(&format::menu_label(&name));
        }
        font.clone().set_value(match settings.font.as_str() {
            "" => DEFAULT_FONT,
            name => name,
        });
        let size = f64::from(settings.font_size);
        let size = labelled(column, "Font size", || spinner((6.0, 72.0), 1.0, size));
        let mut theme = labelled(column, "Theme", Choice::default);
        theme.add_choice("Light|Dark");
        theme.set_value(i32::from(settings.theme == Theme::Dark));
        let threads = settings.search_threads as f64;
        let threads = labelled(column, "Search threads (0: automatic)", || {
            spinner((0.0, 64.0), 1.0, threads)
        });
        let poll = settings.poll_ms as f64;
        let poll = labelled(column, "Check files every (ms)", || {
            spinner((100.0, 60_000.0), 100.0, poll)
        });
        let numbers = check(column, "Show line numbers", settings.line_numbers);
        let ansi = check(column, "Hide terminal colour codes", settings.hide_ansi);
        let session = check(
            column,
            "Open the same files again at the next start",
            settings.restore_session,
        );
        let mut note = Frame::default()
            .with_label("Search threads and the interval apply to files opened from now on.");
        note.set_label_size(11);
        note.set_align(Align::Inside | Align::Left | Align::Wrap);
        move || {
            let name = font.value().unwrap_or_default();
            Settings {
                font: if name == DEFAULT_FONT {
                    String::new()
                } else {
                    name
                },
                font_size: size.value() as i32,
                theme: if theme.value() == 1 {
                    Theme::Dark
                } else {
                    Theme::Light
                },
                search_threads: threads.value() as usize,
                poll_ms: poll.value() as u64,
                line_numbers: numbers.value(),
                hide_ansi: ansi.value(),
                restore_session: session.value(),
                ..settings.clone()
            }
        }
    })?;
    (new != *settings).then_some(new)
}

/// Installed fonts whose names suggest that all characters are equally wide.
fn font_names() -> Vec<String> {
    const HINTS: [&str; 12] = [
        "mono",
        "consol",
        "courier",
        "code",
        "terminal",
        "fixed",
        "menlo",
        "typewriter",
        "term",
        "mingliu",
        "gothic",
        "hack",
    ];
    let mut names: Vec<String> = app::get_font_names()
        .into_iter()
        // The first character tells the style. Only regular ones are listed.
        .filter_map(|n| match n.strip_prefix(' ') {
            Some(name) => Some(name.to_owned()),
            None => cfg!(target_os = "macos").then_some(n),
        })
        .filter(|name| {
            let name = name.to_lowercase();
            // Vertical fonts on Windows start with "@".
            !name.starts_with('@') && HINTS.iter().any(|h| name.contains(h))
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// Widgets that show the selected highlighter.
#[derive(Clone)]
struct Editor {
    list: HoldBrowser,
    form: Flex,
    pattern: Input,
    regex: CheckButton,
    case: CheckButton,
    whole_line: CheckButton,
    foreground: Button,
    background: Button,
    rules: Rc<RefCell<Vec<Highlighter>>>,
}

impl Editor {
    fn selected(&self) -> Option<usize> {
        let line = self.list.value();
        (line > 0).then(|| line as usize - 1)
    }

    fn change(&self, change: impl FnOnce(&mut Highlighter)) {
        if let Some(index) = self.selected() {
            change(&mut self.rules.borrow_mut()[index]);
            self.show_row(index);
        }
    }

    fn show_row(&self, index: usize) {
        let text = row_text(&self.rules.borrow()[index]);
        self.list.clone().set_text(index as i32 + 1, &text);
    }

    /// Fills the list again and selects a row.
    fn show_list(&mut self, select: Option<usize>) {
        self.list.clear();
        for rule in self.rules.borrow().iter() {
            self.list.add(&row_text(rule));
        }
        if let Some(index) = select {
            self.list.select(index as i32 + 1);
        }
        self.show_rule();
    }

    fn show_rule(&mut self) {
        let Some(index) = self.selected() else {
            return self.form.deactivate();
        };
        self.form.activate();
        let rules = self.rules.borrow();
        let rule = &rules[index];
        if self.pattern.value() != rule.pattern {
            self.pattern.set_value(&rule.pattern);
        }
        self.regex.set_value(rule.regex);
        self.case.set_value(rule.case_sensitive);
        self.whole_line.set_value(rule.whole_line);
        show_color(&mut self.foreground, &rule.foreground);
        show_color(&mut self.background, &rule.background);
    }

    fn pick_color(&mut self, field: fn(&mut Highlighter) -> &mut String) {
        let Some(index) = self.selected() else { return };
        let current = field(&mut self.rules.borrow_mut()[index]).clone();
        dialog::message_title("Colour");
        let question = "Use a colour for this?";
        let new = match dialog::choice2_default(question, "Cancel", "Choose...", "None") {
            Some(1) => {
                let start = look::parse_color(&current).unwrap_or(Color::from_rgb(200, 60, 60));
                let mode = dialog::ColorMode::Rgb;
                let (r, g, b) = dialog::color_chooser_with_default("Colour", mode, start.to_rgb());
                format!("#{r:02X}{g:02X}{b:02X}")
            }
            Some(2) => String::new(),
            _ => return,
        };
        *field(&mut self.rules.borrow_mut()[index]) = new;
        self.show_row(index);
        self.show_rule();
    }

    fn move_rule(&mut self, down: bool) {
        let Some(index) = self.selected() else { return };
        let count = self.rules.borrow().len();
        let other = if down {
            index + 1
        } else {
            index.wrapping_sub(1)
        };
        if other < count {
            self.rules.borrow_mut().swap(index, other);
            self.show_list(Some(other));
        }
    }
}

fn row_text(rule: &Highlighter) -> String {
    // "@." ends the formatting codes of the list, so the pattern is shown as it is.
    let color = look::parse_color(&rule.foreground).unwrap_or(Color::Foreground);
    let background = look::parse_color(&rule.background);
    let background = background.map_or(String::new(), |c| format!("@B{}", c.bits()));
    format!("@C{}{background}@.{}", color.bits(), rule.pattern)
}

fn show_color(button: &mut Button, value: &str) {
    let color = look::parse_color(value);
    button.set_label(if color.is_some() { value } else { "None" });
    let shown = color.unwrap_or(Color::Background);
    button.set_color(shown);
    button.set_label_color(Color::contrast(Color::Foreground, shown));
    button.redraw();
}

/// Lets the user edit the highlighters. Returns `None` if nothing changes.
pub fn highlighters(current: &[Highlighter]) -> Option<Vec<Highlighter>> {
    let rules = Rc::new(RefCell::new(current.to_vec()));
    loop {
        let shared = rules.clone();
        run("Highlighters", (620, 430), |column| {
            build_editor(column, shared);
            || ()
        })?;
        rules.borrow_mut().retain(|r| !r.pattern.is_empty());
        let broken = rules.borrow().iter().find_map(|r| {
            look::compile(r)
                .err()
                .map(|e| format!("{}\n\n{e}", r.pattern))
        });
        match broken {
            // Show the window again with everything that was entered.
            Some(message) => dialog::alert_default(&format::label(&message)),
            None => break,
        }
    }
    let rules = rules.borrow().clone();
    (rules != current).then_some(rules)
}

fn build_editor(column: &mut Flex, rules: Rc<RefCell<Vec<Highlighter>>>) {
    let mut note = Frame::default()
        .with_label("If several rules colour the whole line, the first one in the list wins.");
    note.set_align(Align::Inside | Align::Left);
    column.fixed(&note, 20);
    let list = HoldBrowser::default();

    let mut tools = Flex::default().row();
    tools.set_pad(6);
    let tool = |label: &str| Button::default().with_label(label);
    let (mut add, mut remove) = (tool("Add"), tool("Remove"));
    let (mut up, mut down) = (tool("Up"), tool("Down"));
    tools.end();
    column.fixed(&tools, ROW);

    let mut form = Flex::default().column();
    form.set_pad(4);
    let mut pattern = labelled(&mut form, "Pattern", Input::default);
    let mut checks = Flex::default().row();
    let regex = CheckButton::default().with_label("Regular expression");
    let case = CheckButton::default().with_label("Match case");
    let whole_line = CheckButton::default().with_label("Colour the whole line");
    checks.end();
    form.fixed(&checks, 22);
    checks.set_pad(6);
    let foreground = labelled(&mut form, "Text colour", Button::default);
    let background = labelled(&mut form, "Background colour", Button::default);
    form.end();
    column.fixed(&form, 3 * ROW + 22 + 3 * 4);
    pattern.set_trigger(CallbackTrigger::Changed);

    let mut editor = Editor {
        list,
        form,
        pattern,
        regex,
        case,
        whole_line,
        foreground,
        background,
        rules,
    };
    let first = (!editor.rules.borrow().is_empty()).then_some(0);
    editor.show_list(first);

    let mut e = editor.clone();
    editor.list.set_callback(move |_| e.show_rule());
    let e = editor.clone();
    editor
        .pattern
        .set_callback(move |input| e.change(|r| r.pattern = input.value()));
    let e = editor.clone();
    editor
        .regex
        .set_callback(move |b| e.change(|r| r.regex = b.value()));
    let e = editor.clone();
    editor
        .case
        .set_callback(move |b| e.change(|r| r.case_sensitive = b.value()));
    let e = editor.clone();
    editor
        .whole_line
        .set_callback(move |b| e.change(|r| r.whole_line = b.value()));
    let mut e = editor.clone();
    editor
        .foreground
        .set_callback(move |_| e.pick_color(|r| &mut r.foreground));
    let mut e = editor.clone();
    editor
        .background
        .set_callback(move |_| e.pick_color(|r| &mut r.background));

    let mut e = editor.clone();
    add.set_callback(move |_| {
        e.rules.borrow_mut().push(Highlighter {
            background: "#FFE08A".into(),
            foreground: "#1F1F1F".into(),
            ..Default::default()
        });
        let last = e.rules.borrow().len() - 1;
        e.show_list(Some(last));
        let _ = e.pattern.take_focus();
    });
    let mut e = editor.clone();
    remove.set_callback(move |_| {
        if let Some(index) = e.selected() {
            e.rules.borrow_mut().remove(index);
            let count = e.rules.borrow().len();
            e.show_list(count.checked_sub(1).map(|last| index.min(last)));
        }
    });
    let mut e = editor.clone();
    up.set_callback(move |_| e.move_rule(false));
    let mut e = editor.clone();
    down.set_callback(move |_| e.move_rule(true));
}
