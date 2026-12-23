//! The menu bar.

use crate::format;
use crate::message::{Command, Message, Outbox};
use crate::settings::{Settings, Theme};
use fltk::enums::{Key, Shortcut};
use fltk::menu::{MenuFlag, SysMenuBar};
use fltk::prelude::*;
use rlogg_core::encoding::{TextEncoding, NAMES};

/// Builds the whole menu again. This is simpler than changing single items,
/// and only happens after a command.
pub fn fill(
    menu: &mut SysMenuBar,
    settings: &Settings,
    follow: bool,
    encoding: Option<TextEncoding>,
    outbox: &Outbox,
) {
    menu.clear();
    let mut add = |label: &str, shortcut: Shortcut, flag: MenuFlag, message: Message| {
        let outbox = outbox.clone();
        menu.add(label, shortcut, flag, move |_| outbox.send(message.clone()));
    };
    let ctrl = Shortcut::Command;
    let shift = Shortcut::Shift;
    let none = Shortcut::None;
    let normal = MenuFlag::Normal;
    let divider = MenuFlag::MenuDivider;
    let check = |on| {
        if on {
            MenuFlag::Toggle | MenuFlag::Value
        } else {
            MenuFlag::Toggle
        }
    };
    let command = Message::Command;

    add(
        "&File/&Open...\t",
        ctrl | 'o',
        normal,
        command(Command::Open),
    );
    for path in &settings.recent_files {
        let label = format!(
            "&File/Open &recent/{}",
            format::menu_label(&path.to_string_lossy())
        );
        add(&label, none, normal, Message::Open(vec![path.clone()]));
    }
    add(
        "&File/&Reload\t",
        none | Key::F5,
        normal,
        command(Command::Reload),
    );
    add(
        "&File/&Close\t",
        ctrl | 'w',
        divider,
        command(Command::CloseTab),
    );
    add(
        "&File/&Save filtered lines...\t",
        ctrl | 's',
        normal,
        command(Command::SaveFiltered),
    );
    add(
        "&File/Save selected &lines...\t",
        ctrl | shift | 's',
        divider,
        command(Command::SaveSelection),
    );
    add("&File/&Quit\t", ctrl | 'q', normal, command(Command::Quit));

    add("&Edit/&Copy\t", ctrl | 'c', normal, command(Command::Copy));
    add(
        "&Edit/Select &all\t",
        ctrl | 'a',
        divider,
        command(Command::SelectAll),
    );
    add(
        "&Edit/&Find...\t",
        ctrl | 'f',
        normal,
        command(Command::ShowFind),
    );
    let find = |forward| Message::Find { forward };
    add("&Edit/Find &next\t", none | Key::F3, normal, find(true));
    add(
        "&Edit/Find &previous\t",
        shift | Key::F3,
        normal,
        find(false),
    );
    add(
        "&Edit/&Search in the whole file\t",
        ctrl | shift | 'f',
        divider,
        command(Command::FocusSearch),
    );
    add(
        "&Edit/&Go to line...\t",
        ctrl | 'g',
        divider,
        command(Command::GoToLine),
    );
    add(
        "&Edit/&Mark or unmark lines\t",
        ctrl | 'm',
        normal,
        command(Command::ToggleMark),
    );
    let mark = |forward| command(Command::NextMark { forward });
    add("&Edit/Next mar&k\t", none | Key::F2, normal, mark(true));
    add(
        "&Edit/Previous mark\t",
        shift | Key::F2,
        normal,
        mark(false),
    );
    add(
        "&Edit/Remove all marks\t",
        none,
        normal,
        command(Command::ClearMarks),
    );

    add(
        "&View/&Follow the end of the file\t",
        ctrl | 't',
        check(follow) | divider,
        command(Command::ToggleFollow),
    );
    let line_numbers = check(settings.line_numbers);
    let hide_ansi = check(settings.hide_ansi);
    let dark = check(settings.theme == Theme::Dark) | divider;
    add(
        "&View/&Line numbers\t",
        none,
        line_numbers,
        command(Command::LineNumbers),
    );
    add(
        "&View/Hide &colour codes\t",
        none,
        hide_ansi,
        command(Command::HideAnsi),
    );
    add(
        "&View/&Dark theme\t",
        none,
        dark,
        command(Command::DarkTheme),
    );
    let zoom = |steps| command(Command::Zoom(steps));
    add("&View/Zoom &in\t", ctrl | '=', normal, zoom(1));
    add("&View/Zoom &out\t", ctrl | '-', normal, zoom(-1));
    add("&View/Normal &size\t", ctrl | '0', divider, zoom(0));
    let next = |forward| command(Command::NextTab { forward });
    add("&View/&Next file\t", ctrl | Key::Tab, normal, next(true));
    add(
        "&View/&Previous file\t",
        ctrl | shift | Key::Tab,
        normal,
        next(false),
    );
    let radio = |on| {
        if on {
            MenuFlag::Radio | MenuFlag::Value
        } else {
            MenuFlag::Radio
        }
    };
    add(
        "&Tools/&Highlighters...\t",
        none,
        normal,
        command(Command::Highlighters),
    );
    add(
        "&Tools/&Preferences...\t",
        none,
        normal,
        command(Command::Preferences),
    );

    let detect = radio(encoding.is_none()) | divider;
    add(
        "En&coding/&Detect\t",
        none,
        detect,
        command(Command::Encoding(None)),
    );
    for &name in NAMES {
        let on = radio(encoding.is_some_and(|c| c.name() == name));
        let label = format!("En&coding/{name}\t");
        add(&label, none, on, command(Command::Encoding(Some(name))));
    }
    add(
        "&Help/&Licences...\t",
        none,
        normal,
        command(Command::Licences),
    );
    add(
        "&Help/&About rlogg\t",
        none,
        normal,
        command(Command::About),
    );
    menu.redraw();
}
