//! What the view tells JS.

use gpui::Modifiers;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

impl From<Modifiers> for Held {
    fn from(modifiers: Modifiers) -> Self {
        Held {
            shift: modifiers.shift,
            ctrl: modifiers.control,
            alt: modifiers.alt,
            meta: modifiers.platform,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    /// The view has another size, scrolled, or shows other lines.
    Viewport,
    /// Whether keys go to the editor: it has focus in the active window.
    Focus { focused: bool },
    /// A press that is the editor's. `key` is GPUI's name of it, and `text` what
    /// it types if the editor turns out to have no command for it.
    Key {
        key: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        repeat: bool,
        #[serde(flatten)]
        held: Held,
    },
    /// Text that the input method typed, or, when `composing`, may still change.
    /// `selected` is what is selected of it. Answer with the number of the input.
    Text {
        input: u64,
        text: String,
        composing: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        selected: Option<(usize, usize)>,
        /// What it replaces instead of the composed text or the selection.
        #[serde(skip_serializing_if = "Option::is_none")]
        replaces: Option<(usize, usize)>,
    },
    Mouse {
        phase: Phase,
        x: f32,
        y: f32,
        /// As `MouseEvent.button` has it.
        button: i32,
        clicks: usize,
        /// In milliseconds, from a start of the view's own.
        time: u64,
        #[serde(flatten)]
        held: Held,
    },
    /// Text of another app, or of another view, was dropped at a point.
    Drop { text: String, x: f32, y: f32 },
    /// A command of the Edit menu or the context menu.
    Command {
        command: Command,
        /// What there is to paste.
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Down,
    Move,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Command {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}
