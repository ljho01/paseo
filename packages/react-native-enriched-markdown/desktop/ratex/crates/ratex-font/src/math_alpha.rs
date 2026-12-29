//! Mathematical Alphanumeric Symbols (U+1D400–U+1D7FF) — KaTeX `wide-character.ts`.

use crate::FontId;

/// The fonts of a mathematical alphanumeric symbol. The KaTeX fonts have them at the places of the
/// plain letters and digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WideCharacterFont {
    /// The font whose measures KaTeX goes by.
    pub metrics: FontId,
    /// The font its style sheet has for the symbol's class in math mode, and in text mode.
    pub math: FontId,
    pub text: FontId,
}

/// KaTeX refuses the character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsupportedCharacter;

const fn same(font: FontId) -> WideCharacterFont {
    WideCharacterFont {
        metrics: font,
        math: font,
        text: font,
    }
}

const BOLD: WideCharacterFont = same(FontId::MainBold);
const ITALIC: WideCharacterFont = WideCharacterFont {
    metrics: FontId::MathItalic,
    math: FontId::MathItalic,
    text: FontId::MainItalic,
};
const BOLD_ITALIC: WideCharacterFont = WideCharacterFont {
    metrics: FontId::MainBoldItalic,
    math: FontId::MathBoldItalic,
    text: FontId::MathBoldItalic,
};
const BOLD_FRAKTUR: WideCharacterFont = WideCharacterFont {
    metrics: FontId::FrakturRegular,
    math: FontId::FrakturBold,
    text: FontId::FrakturBold,
};
const SCRIPT: WideCharacterFont = same(FontId::ScriptRegular);
const FRAKTUR: WideCharacterFont = same(FontId::FrakturRegular);
const DOUBLE_STRUCK: WideCharacterFont = same(FontId::AmsRegular);
const SANS_SERIF: WideCharacterFont = same(FontId::SansSerifRegular);
const BOLD_SANS_SERIF: WideCharacterFont = same(FontId::SansSerifBold);
const ITALIC_SANS_SERIF: WideCharacterFont = same(FontId::SansSerifItalic);
const MONOSPACE: WideCharacterFont = same(FontId::TypewriterRegular);

/// Whether a character is in the block, which KaTeX tells by its first UTF-16 unit.
pub fn is_wide_character(ch: char) -> bool {
    ('\u{1D400}'..='\u{1D7FF}').contains(&ch)
}

/// The fonts of a character of the block. KaTeX has none for some of the alphabets, whose letters it
/// treats as any other character.
pub fn wide_character_font(ch: char) -> Result<Option<WideCharacterFont>, UnsupportedCharacter> {
    Ok(match ch as u32 {
        letter @ 0x1D400..=0x1D6A3 => match (letter - 0x1D400) / 26 {
            0 | 1 => Some(BOLD),
            2 | 3 => Some(ITALIC),
            4 | 5 => Some(BOLD_ITALIC),
            6 => Some(SCRIPT),
            10 | 11 => Some(FRAKTUR),
            12 | 13 => Some(DOUBLE_STRUCK),
            14 | 15 => Some(BOLD_FRAKTUR),
            16 | 17 => Some(SANS_SERIF),
            18 | 19 => Some(BOLD_SANS_SERIF),
            20 | 21 => Some(ITALIC_SANS_SERIF),
            24 | 25 => Some(MONOSPACE),
            _ => None,
        },
        0x1D6A5 | 0x1D6A6 => Some(BOLD),
        0x1D6A7..=0x1D7CD => None,
        digit @ 0x1D7CE..=0x1D7FF => match (digit - 0x1D7CE) / 10 {
            0 => Some(BOLD),
            2 => Some(SANS_SERIF),
            3 => Some(BOLD_SANS_SERIF),
            4 => Some(MONOSPACE),
            _ => None,
        },
        _ => return Err(UnsupportedCharacter),
    })
}

/// The plain letter or digit in whose place the KaTeX fonts have a symbol, for those KaTeX lists.
pub fn wide_character_letter(ch: char) -> Option<char> {
    let letter = match ch {
        '\u{1D7CE}'..='\u{1D7FF}' => u32::from('0') + (ch as u32 - 0x1D7CE) % 10,
        // The small letters of these two alphabets are elsewhere in the block or missing.
        '\u{1D49C}'..='\u{1D4B5}' => u32::from('A') + (ch as u32 - 0x1D49C),
        '\u{1D538}'..='\u{1D551}' => u32::from('A') + (ch as u32 - 0x1D538),
        '\u{1D55C}' => u32::from('k'),
        '\u{1D552}'..='\u{1D56B}' => return None,
        '\u{1D400}'..='\u{1D6A3}' => {
            let place = (ch as u32 - 0x1D400) % 52;
            if place < 26 {
                u32::from('A') + place
            } else {
                u32::from('a') + place - 26
            }
        }
        _ => return None,
    };
    wide_character_font(ch).ok()??;
    char::from_u32(letter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_at_their_plain_places() {
        for (wide, plain) in [
            ('𝐀', 'A'),
            ('𝑧', 'z'),
            ('𝒜', 'A'),
            ('𝔞', 'a'),
            ('𝕂', 'K'),
            ('𝕜', 'k'),
            ('𝖟', 'z'),
            ('𝟎', '0'),
            ('𝟿', '9'),
        ] {
            assert_eq!(wide_character_letter(wide), Some(plain), "{wide}");
        }
        for wide in ['𝕒', '𝒶', '𝓐', '𝟘', '𝜶', 'A'] {
            assert_eq!(wide_character_letter(wide), None, "{wide}");
        }
    }

    #[test]
    fn a_font_can_differ_from_the_one_measured() {
        let font = wide_character_font('𝖟').unwrap().unwrap();
        assert_eq!(font.metrics, FontId::FrakturRegular);
        assert_eq!(font.math, FontId::FrakturBold);
        assert_eq!(
            wide_character_font('𝑎').unwrap().unwrap().text,
            FontId::MainItalic
        );
    }

    #[test]
    fn alphabets_without_a_font() {
        assert_eq!(wide_character_font('𝓐'), Ok(None));
        assert_eq!(wide_character_font('𝚤'), Err(UnsupportedCharacter));
    }
}
