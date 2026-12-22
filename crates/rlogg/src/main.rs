//! rlogg, a fast explorer for very large log files.

// Do not open a console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dialogs;
mod export;
mod find_bar;
mod format;
mod grid;
mod log_view;
mod look;
mod menu_bar;
mod message;
mod model;
mod scroll;
mod selection;
mod settings;
mod tab;
mod ui;

use settings::Settings;
use std::path::PathBuf;

const USAGE: &str = "usage: rlogg [--settings FILE] [FILE]...";

fn main() {
    let mut files = Vec::new();
    let mut settings_path = settings::default_path();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--settings") => settings_path = args.next().map(PathBuf::from),
            Some("--version") => return println!("rlogg {}", env!("CARGO_PKG_VERSION")),
            Some("--help") => return println!("{USAGE}"),
            _ => files.push(PathBuf::from(arg)),
        }
    }
    let (settings, problem) = match &settings_path {
        Some(path) => Settings::load(path),
        None => Default::default(),
    };
    let mut ui = ui::Ui::new(settings, settings_path);
    if let Some(problem) = problem {
        fltk::dialog::alert_default(&format!("Cannot read the settings:\n{problem}"));
    }
    if ui.settings.restore_session {
        ui.restore_session();
    }
    ui.open_paths(files);
    ui.run();
}
