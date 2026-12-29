mod data;
pub mod faces;
pub mod font_id;
pub mod math_alpha;
pub mod metrics;
pub mod symbols;

pub use faces::{ascent_and_descent, font_data, glyph, Glyph};
pub use font_id::FontId;
pub use math_alpha::{
    is_wide_character, wide_character_font, wide_character_letter, UnsupportedCharacter,
    WideCharacterFont,
};
pub use metrics::{
    get_char_metrics, get_char_metrics_for_mode, get_char_metrics_with_fallback,
    get_global_metrics, CharMetrics, MathConstants, MATH_CONSTANTS_BY_SIZE,
};
pub use symbols::{
    get_math_symbol, get_symbol, get_text_symbol, Group, Mode, SymbolFont, SymbolInfo,
};
