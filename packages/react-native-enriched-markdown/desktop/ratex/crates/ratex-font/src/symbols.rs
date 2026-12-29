use crate::data::symbols_data::{self, SymbolEntry};
use crate::math_alpha::wide_character_letter;

/// A symbol's mode in TeX.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Math,
    Text,
}

/// The font family for a symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolFont {
    Main,
    Ams,
}

/// The group/atom type of a symbol, determining spacing behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Bin,
    Close,
    Inner,
    Open,
    Punct,
    Rel,
    AccentToken,
    MathOrd,
    OpToken,
    Spacing,
    TextOrd,
}

impl Group {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "bin" => Some(Self::Bin),
            "close" => Some(Self::Close),
            "inner" => Some(Self::Inner),
            "open" => Some(Self::Open),
            "punct" => Some(Self::Punct),
            "rel" => Some(Self::Rel),
            "accent-token" => Some(Self::AccentToken),
            "mathord" => Some(Self::MathOrd),
            "op-token" => Some(Self::OpToken),
            "spacing" => Some(Self::Spacing),
            "textord" => Some(Self::TextOrd),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bin => "bin",
            Self::Close => "close",
            Self::Inner => "inner",
            Self::Open => "open",
            Self::Punct => "punct",
            Self::Rel => "rel",
            Self::AccentToken => "accent-token",
            Self::MathOrd => "mathord",
            Self::OpToken => "op-token",
            Self::Spacing => "spacing",
            Self::TextOrd => "textord",
        }
    }

    pub fn is_atom(self) -> bool {
        matches!(
            self,
            Self::Bin | Self::Close | Self::Inner | Self::Open | Self::Punct | Self::Rel
        )
    }
}

/// Information about a resolved symbol.
#[derive(Debug, Clone)]
pub struct SymbolInfo {
    pub font: SymbolFont,
    pub group: Group,
    /// The character that is drawn, `replace` in KaTeX.
    pub codepoint: Option<char>,
}

/// Look up a symbol by the name KaTeX has it under: a command like `\\alpha`, or a character.
pub fn get_symbol(name: &str, mode: Mode) -> Option<SymbolInfo> {
    let table: &[SymbolEntry] = match mode {
        Mode::Math => symbols_data::MATH,
        Mode::Text => symbols_data::TEXT,
    };
    if let Ok(index) = table.binary_search_by_key(&name, |entry| entry.0) {
        let (_, font, group, codepoint) = table[index];
        return Some(SymbolInfo {
            font,
            group,
            codepoint,
        });
    }
    let mut chars = name.chars();
    let (first, None) = (chars.next()?, chars.next()) else {
        return None;
    };
    wide_character_letter(first).map(|letter| SymbolInfo {
        font: SymbolFont::Main,
        group: match mode {
            Mode::Math => Group::MathOrd,
            Mode::Text => Group::TextOrd,
        },
        codepoint: Some(letter),
    })
}

/// Look up a symbol by name in math mode.
pub fn get_math_symbol(name: &str) -> Option<SymbolInfo> {
    get_symbol(name, Mode::Math)
}

/// Look up a symbol by name in text mode.
pub fn get_text_symbol(name: &str) -> Option<SymbolInfo> {
    get_symbol(name, Mode::Text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_equiv() {
        let sym = get_math_symbol("\\equiv").unwrap();
        assert_eq!(sym.group, Group::Rel);
        assert_eq!(sym.font, SymbolFont::Main);
        assert_eq!(sym.codepoint, Some('\u{2261}'));
    }

    #[test]
    fn test_get_alpha() {
        let sym = get_math_symbol("\\alpha").unwrap();
        assert_eq!(sym.group, Group::MathOrd);
        assert_eq!(sym.codepoint, Some('\u{03B1}'));
    }

    #[test]
    fn test_get_plus() {
        let sym = get_math_symbol("+").unwrap();
        assert_eq!(sym.group, Group::Bin);
    }

    #[test]
    fn test_get_lparen() {
        let sym = get_math_symbol("\\lparen").unwrap();
        assert_eq!(sym.group, Group::Open);
        assert_eq!(sym.codepoint, Some('('));
    }

    #[test]
    fn test_get_rparen() {
        let sym = get_math_symbol("\\rparen").unwrap();
        assert_eq!(sym.group, Group::Close);
        assert_eq!(sym.codepoint, Some(')'));
    }

    #[test]
    fn test_get_sum() {
        let sym = get_math_symbol("\\sum").unwrap();
        assert_eq!(sym.group, Group::OpToken);
    }

    #[test]
    fn test_get_int() {
        let sym = get_math_symbol("\\int").unwrap();
        assert_eq!(sym.group, Group::OpToken);
    }

    #[test]
    fn test_get_frac_not_a_symbol() {
        // \frac is a command, not a symbol
        assert!(get_math_symbol("\\frac").is_none());
    }

    #[test]
    fn test_text_mode_hash() {
        let sym = get_text_symbol("\\#").unwrap();
        assert_eq!(sym.group, Group::TextOrd);
    }

    #[test]
    fn test_math_forall() {
        let sym = get_math_symbol("\\forall").unwrap();
        assert_eq!(sym.codepoint, Some('\u{2200}'));
    }

    #[test]
    fn test_ams_symbol() {
        let sym = get_math_symbol("\\beth").unwrap();
        assert_eq!(sym.font, SymbolFont::Ams);
        assert_eq!(sym.codepoint, Some('\u{2136}'));
    }

    #[test]
    fn test_equals_is_rel() {
        let sym = get_math_symbol("=").unwrap();
        assert_eq!(sym.group, Group::Rel);
    }

    #[test]
    fn test_nonexistent() {
        assert!(get_math_symbol("\\nonexistent_command_xyz").is_none());
    }

    #[test]
    fn test_digit_is_textord() {
        // In KaTeX, digits in math mode are classified as "textord"
        for d in '0'..='9' {
            let name = d.to_string();
            let sym = get_math_symbol(&name).unwrap();
            assert_eq!(sym.group, Group::TextOrd, "digit {} should be textord", d);
        }
    }

    #[test]
    fn test_letters_are_mathord() {
        for ch in 'a'..='z' {
            let name = ch.to_string();
            let sym = get_math_symbol(&name).unwrap();
            assert_eq!(sym.group, Group::MathOrd, "letter {} should be mathord", ch);
        }
    }

    #[test]
    fn test_accept_unicode_char_by_name() {
        // KaTeX acceptUnicodeChar: symbol can be looked up by replace (Unicode char) as name
        let sym = get_symbol("α", Mode::Math).unwrap();
        assert_eq!(sym.group, Group::MathOrd);
        assert_eq!(sym.codepoint, Some('α'));
    }

    #[test]
    fn tables_are_sorted() {
        for table in [symbols_data::MATH, symbols_data::TEXT] {
            assert!(table.windows(2).all(|pair| pair[0].0 < pair[1].0));
        }
    }

    #[test]
    fn mathematical_alphanumerics_are_letters() {
        let sym = get_symbol("\u{1D400}", Mode::Math).unwrap();
        assert_eq!((sym.group, sym.codepoint), (Group::MathOrd, Some('A')));
        assert!(get_symbol("\u{1D4D0}", Mode::Math).is_none());
    }

    #[test]
    fn extensions_of_other_engines_are_not_symbols() {
        assert!(get_symbol("\u{25CB}", Mode::Math).is_none());
    }
}
