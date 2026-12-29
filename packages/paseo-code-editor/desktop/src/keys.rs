//! Which key presses are the editor's.

use gpui::Keystroke;
use serde::Deserialize;

/// A key without what Shift makes of it, by GPUI's name, and the modifiers held
/// with it. `meta` is Command on macOS.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Chord {
    pub key: String,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

impl Chord {
    pub fn of(keystroke: &Keystroke) -> Chord {
        let (key, shifted) = plain(&keystroke.key);
        let held = keystroke.modifiers;
        Chord {
            key: key.to_string(),
            shift: held.shift || shifted,
            ctrl: held.control,
            alt: held.alt,
            meta: held.platform,
        }
    }
}

/// The key on a US keyboard that types a symbol with Shift. GPUI may name that
/// symbol without saying that Shift is held.
fn plain(name: &str) -> (&str, bool) {
    const SHIFTED: [(&str, &str); 21] = [
        (")", "0"),
        ("!", "1"),
        ("@", "2"),
        ("#", "3"),
        ("$", "4"),
        ("%", "5"),
        ("^", "6"),
        ("&", "7"),
        ("*", "8"),
        ("(", "9"),
        ("~", "`"),
        ("_", "-"),
        ("+", "="),
        ("{", "["),
        ("}", "]"),
        ("|", "\\"),
        (":", ";"),
        ("\"", "'"),
        ("<", ","),
        (">", "."),
        ("?", "/"),
    ];
    SHIFTED
        .iter()
        .find(|(symbol, _)| *symbol == name)
        .map_or((name, false), |(_, key)| (key, true))
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Keys {
    /// What the editor has a command for.
    pub commands: Vec<Chord>,
    /// The app's own shortcuts, which come first.
    pub app: Vec<Chord>,
    /// Keys are commands and type nothing, as in Vim's normal mode.
    pub modal: bool,
    /// Everything with Control is a command, as in Vim's insert mode.
    pub control: bool,
    /// Tab moves the focus on, as after Escape.
    pub tab_leaves: bool,
}

impl Keys {
    pub fn claim(&self, keystroke: &Keystroke) -> bool {
        let chord = Chord::of(keystroke);
        if self.app.contains(&chord) || (self.tab_leaves && chord.key == "tab") {
            return false;
        }
        if self.commands.contains(&chord) {
            return true;
        }
        if chord.meta {
            return false;
        }
        let edits = matches!(
            chord.key.as_str(),
            "enter"
                | "tab"
                | "backspace"
                | "delete"
                | "escape"
                | "home"
                | "end"
                | "pageup"
                | "pagedown"
                | "up"
                | "down"
                | "left"
                | "right"
        );
        edits || self.modal || (self.control && chord.ctrl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(keystroke: &'static str) -> Keystroke {
        Keystroke::parse(keystroke).unwrap()
    }

    fn chord(keystroke: &'static str) -> Chord {
        Chord::of(&press(keystroke))
    }

    #[test]
    fn typing_is_left_to_the_input_method() {
        let keys = Keys {
            commands: vec![chord("cmd-/"), chord("ctrl-k"), chord("alt-shift-a")],
            app: vec![chord("cmd-k"), chord("alt-left")],
            ..Keys::default()
        };
        for claimed in [
            "cmd-/",
            "ctrl-k",
            "alt-shift-a",
            "enter",
            "shift-up",
            "escape",
        ] {
            assert!(keys.claim(&press(claimed)), "{claimed}");
        }
        for left in [
            "a", "shift-a", "alt-a", "cmd-k", "alt-left", "cmd-j", "ctrl-q", "space",
        ] {
            assert!(!keys.claim(&press(left)), "{left}");
        }
    }

    #[test]
    fn keys_are_commands_in_a_modal_editor() {
        let keys = Keys {
            app: vec![chord("cmd-k")],
            modal: true,
            ..Keys::default()
        };
        assert!(keys.claim(&press("j")));
        assert!(keys.claim(&press("ctrl-r")));
        assert!(!keys.claim(&press("cmd-k")));
        assert!(!keys.claim(&press("cmd-c")));
    }

    #[test]
    fn tab_leaves_even_where_it_has_a_command() {
        let mut keys = Keys {
            commands: vec![chord("tab"), chord("shift-tab")],
            ..Keys::default()
        };
        assert!(keys.claim(&press("tab")));
        keys.tab_leaves = true;
        assert!(!keys.claim(&press("tab")));
        assert!(!keys.claim(&press("shift-tab")));
    }

    #[test]
    fn a_shifted_symbol_is_its_key_with_shift() {
        assert_eq!(chord("cmd-shift-["), chord("cmd-{"));
    }
}
