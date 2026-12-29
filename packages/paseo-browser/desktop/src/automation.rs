//! What an agent's keys are on a Mac keyboard.

/// A key as AppKit describes it. The characters are those of a US keyboard.
#[derive(Debug, PartialEq)]
pub struct Key {
    /// The virtual key code.
    pub code: u16,
    pub characters: String,
    pub shift: bool,
    pub kind: KeyKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyKind {
    Text,
    /// Does what AppKit's key bindings give this selector for.
    Command(&'static str),
    /// Does nothing by itself, as F5.
    Function,
    Modifier(Modifier),
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Modifier {
    Command,
    Shift,
    CapsLock,
    Option,
    Control,
}

/// No key has this code, so a page reads it as unidentified.
const NO_KEY: u16 = 0xffff;

/// The keys that type something: the character, the one with Shift, and the code.
const TEXT_KEYS: [(char, char, u16); 48] = [
    ('a', 'A', 0),
    ('s', 'S', 1),
    ('d', 'D', 2),
    ('f', 'F', 3),
    ('h', 'H', 4),
    ('g', 'G', 5),
    ('z', 'Z', 6),
    ('x', 'X', 7),
    ('c', 'C', 8),
    ('v', 'V', 9),
    ('b', 'B', 11),
    ('q', 'Q', 12),
    ('w', 'W', 13),
    ('e', 'E', 14),
    ('r', 'R', 15),
    ('y', 'Y', 16),
    ('t', 'T', 17),
    ('1', '!', 18),
    ('2', '@', 19),
    ('3', '#', 20),
    ('4', '$', 21),
    ('6', '^', 22),
    ('5', '%', 23),
    ('=', '+', 24),
    ('9', '(', 25),
    ('7', '&', 26),
    ('-', '_', 27),
    ('8', '*', 28),
    ('0', ')', 29),
    (']', '}', 30),
    ('o', 'O', 31),
    ('u', 'U', 32),
    ('[', '{', 33),
    ('i', 'I', 34),
    ('p', 'P', 35),
    ('l', 'L', 37),
    ('j', 'J', 38),
    ('\'', '"', 39),
    ('k', 'K', 40),
    (';', ':', 41),
    ('\\', '|', 42),
    (',', '<', 43),
    ('/', '?', 44),
    ('n', 'N', 45),
    ('m', 'M', 46),
    ('.', '>', 47),
    (' ', ' ', 49),
    ('`', '~', 50),
];

const FUNCTION_KEYS: [u16; 20] = [
    122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90,
];

/// The key that Electron's accelerators call `name`, in any case.
pub fn key(name: &str) -> Key {
    let mut characters = name.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        return text_key(character);
    }
    let name = name.to_ascii_lowercase();
    let (code, characters, kind) = match name.as_str() {
        "space" => return text_key(' '),
        "plus" => return text_key('+'),
        "enter" | "return" => (36, '\r', KeyKind::Command("insertNewline:")),
        "tab" => (48, '\t', KeyKind::Command("insertTab:")),
        "backspace" => (51, '\u{7f}', KeyKind::Command("deleteBackward:")),
        "escape" | "esc" => (53, '\u{1b}', KeyKind::Command("cancelOperation:")),
        "insert" => (114, '\u{f727}', KeyKind::Function),
        "delete" => (117, '\u{f728}', KeyKind::Command("deleteForward:")),
        "home" => (
            115,
            '\u{f729}',
            KeyKind::Command("scrollToBeginningOfDocument:"),
        ),
        "end" => (119, '\u{f72b}', KeyKind::Command("scrollToEndOfDocument:")),
        "pageup" => (116, '\u{f72c}', KeyKind::Command("scrollPageUp:")),
        "pagedown" => (121, '\u{f72d}', KeyKind::Command("scrollPageDown:")),
        "up" => (126, '\u{f700}', KeyKind::Command("moveUp:")),
        "down" => (125, '\u{f701}', KeyKind::Command("moveDown:")),
        "left" => (123, '\u{f702}', KeyKind::Command("moveLeft:")),
        "right" => (124, '\u{f703}', KeyKind::Command("moveRight:")),
        "command" | "cmd" | "commandorcontrol" | "cmdorctrl" | "super" | "meta" => {
            return modifier_key(55, Modifier::Command)
        }
        "shift" => return modifier_key(56, Modifier::Shift),
        "capslock" => return modifier_key(57, Modifier::CapsLock),
        "alt" | "option" | "altgr" => return modifier_key(58, Modifier::Option),
        "control" | "ctrl" => return modifier_key(59, Modifier::Control),
        _ => return function_key(&name),
    };
    Key {
        code,
        characters: characters.to_string(),
        shift: false,
        kind,
    }
}

fn text_key(character: char) -> Key {
    let found = TEXT_KEYS
        .iter()
        .find(|(plain, shifted, _)| *plain == character || *shifted == character);
    Key {
        code: found.map_or(NO_KEY, |(_, _, code)| *code),
        characters: character.to_string(),
        // As in Electron, a capital letter comes without Shift.
        shift: found.is_some_and(|(plain, _, _)| *plain != character)
            && !character.is_ascii_uppercase(),
        kind: KeyKind::Text,
    }
}

fn modifier_key(code: u16, modifier: Modifier) -> Key {
    Key {
        code,
        characters: String::new(),
        shift: false,
        kind: KeyKind::Modifier(modifier),
    }
}

fn function_key(name: &str) -> Key {
    let number = name
        .strip_prefix('f')
        .and_then(|number| number.parse::<u16>().ok())
        .filter(|number| (1..=20).contains(number));
    let Some(number) = number else {
        return Key {
            code: NO_KEY,
            characters: String::new(),
            shift: false,
            kind: KeyKind::Unknown,
        };
    };
    let character = char::from_u32(0xf703 + u32::from(number)).unwrap_or_default();
    Key {
        code: FUNCTION_KEYS[usize::from(number) - 1],
        characters: character.to_string(),
        shift: false,
        kind: KeyKind::Function,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_is_the_key_that_types_it() {
        let plain = key("a");
        assert_eq!(
            (plain.code, plain.shift, plain.kind),
            (0, false, KeyKind::Text)
        );
        let capital = key("A");
        assert_eq!((capital.code, capital.shift), (0, false));
        assert_eq!(capital.characters, "A");
        let symbol = key("!");
        assert_eq!((symbol.code, symbol.shift), (18, true));
        assert_eq!(key("Space"), key(" "));
        let elsewhere = key("한");
        assert_eq!(
            (elsewhere.code, elsewhere.characters.as_str()),
            (NO_KEY, "한")
        );
    }

    #[test]
    fn a_named_key_does_what_it_does_on_a_mac() {
        assert_eq!(key("Down").kind, KeyKind::Command("moveDown:"));
        assert_eq!(key("backspace").kind, KeyKind::Command("deleteBackward:"));
        assert_eq!(key("Control").kind, KeyKind::Modifier(Modifier::Control));
        let refresh = key("F5");
        assert_eq!(
            (refresh.code, refresh.characters.as_str()),
            (96, "\u{f708}")
        );
        for unknown in ["Nope", "F21", "F0", ""] {
            assert_eq!(key(unknown).kind, KeyKind::Unknown, "{unknown}");
        }
    }
}
