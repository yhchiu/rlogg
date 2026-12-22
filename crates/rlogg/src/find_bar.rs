//! The bar for quick find.

use crate::message::{Command, Message, Outbox};
use fltk::app;
use fltk::button::{Button, ToggleButton};
use fltk::enums::{Align, CallbackTrigger, Event, Key};
use fltk::frame::Frame;
use fltk::group::Flex;
use fltk::input::Input;
use fltk::prelude::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub struct FindBar {
    pub row: Flex,
    pub input: Input,
    pub regex: ToggleButton,
    pub case: ToggleButton,
    pub result: Frame,
    /// Identifies the latest request, so that late answers are ignored.
    pub serial: u64,
    pub cancel: Arc<AtomicBool>,
}

impl FindBar {
    pub fn new(outbox: &Outbox) -> Self {
        let mut row = Flex::default().row();
        row.set_margin(3);
        row.set_pad(3);
        let label = Frame::default().with_label("Find:");
        row.fixed(&label, 40);
        let mut input = Input::default();
        input.set_trigger(CallbackTrigger::Changed);
        let sender = outbox.clone();
        input.set_callback(move |_| sender.send(Message::FindChanged));
        let sender = outbox.clone();
        input.handle(move |_, event| {
            if event != Event::KeyDown {
                return false;
            }
            match app::event_key() {
                Key::Enter | Key::KPEnter => sender.send(Message::Find {
                    forward: !app::is_event_shift(),
                }),
                Key::Escape => sender.command(Command::HideFind),
                _ => return false,
            }
            true
        });
        let toggle = |label: &str, tooltip: &str| {
            let mut button = ToggleButton::default().with_label(label);
            button.set_tooltip(tooltip);
            button.clear_visible_focus();
            let sender = outbox.clone();
            button.set_callback(move |_| sender.send(Message::FindChanged));
            button
        };
        let regex = toggle(".*", "Regular expression");
        let case = toggle("Aa", "Match case");
        let button = |label: &str, tooltip: &str, message: Message| {
            let mut button = Button::default().with_label(label);
            button.set_tooltip(tooltip);
            button.clear_visible_focus();
            let sender = outbox.clone();
            button.set_callback(move |_| sender.send(message.clone()));
            button
        };
        let previous = button(
            "@-28>",
            "Previous (Shift+Enter)",
            Message::Find { forward: false },
        );
        let next = button("@-22>", "Next (Enter)", Message::Find { forward: true });
        let close = button(
            "Close",
            "Close (Escape)",
            Message::Command(Command::HideFind),
        );
        let mut result = Frame::default();
        result.set_align(Align::Inside | Align::Left | Align::Clip);
        row.fixed(&regex, 30);
        row.fixed(&case, 30);
        row.fixed(&previous, 30);
        row.fixed(&next, 30);
        row.fixed(&close, 52);
        row.fixed(&result, 260);
        row.end();
        row.hide();
        FindBar {
            row,
            input,
            regex,
            case,
            result,
            serial: 0,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}
