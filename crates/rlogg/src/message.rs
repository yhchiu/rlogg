//! Messages from widgets and background threads to the main loop.

use crate::log_view::ViewEvent;
use crate::model::{FilterMode, Pane};
use std::path::PathBuf;
use std::sync::mpsc;

pub type TabId = u64;

#[derive(Clone, Debug)]
pub enum Message {
    /// Something changed in the background.
    Document(TabId),
    View(TabId, Pane, ViewEvent),
    Search(TabId),
    ClearSearch(TabId),
    SearchMenu(TabId),
    Filter(TabId, FilterMode),
    CloseTab(TabId),
    TabSelected,
    Open(Vec<PathBuf>),
    /// The text to find was edited.
    FindChanged,
    Find {
        forward: bool,
    },
    Found {
        serial: u64,
        tab: TabId,
        pane: Pane,
        forward: bool,
        result: Result<Option<u64>, String>,
    },
    Saved(Result<u64, String>),
    Command(Command),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Open,
    CloseTab,
    Reload,
    SaveFiltered,
    SaveSelection,
    Quit,
    Copy,
    SelectAll,
    GoToLine,
    ShowFind,
    HideFind,
    FocusSearch,
    ToggleFollow,
    ToggleMark,
    NextMark { forward: bool },
    ClearMarks,
    Encoding(Option<&'static str>),
    LineNumbers,
    HideAnsi,
    DarkTheme,
    Zoom(i32),
    NextTab { forward: bool },
    Highlighters,
    Preferences,
    Licences,
    About,
}

/// Sends messages to the main loop from any thread.
#[derive(Clone)]
pub struct Outbox(mpsc::Sender<Message>);

impl Outbox {
    pub fn new() -> (Self, mpsc::Receiver<Message>) {
        let (sender, receiver) = mpsc::channel();
        (Outbox(sender), receiver)
    }

    pub fn send(&self, message: Message) {
        // Fails only while the program is ending.
        let _ = self.0.send(message);
        fltk::app::awake();
    }

    pub fn command(&self, command: Command) {
        self.send(Message::Command(command));
    }
}
