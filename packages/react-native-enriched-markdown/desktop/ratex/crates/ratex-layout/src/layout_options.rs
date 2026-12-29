use ratex_font::{get_global_metrics, MathConstants};
use ratex_types::{Color, MathStyle};

/// The size of `\normalsize`.
pub const BASE_SIZE: u8 = 6;

/// Each element contains [textsize, scriptsize, scriptscriptsize].
/// The size mappings are taken from TeX with \normalsize=10pt.
const SIZE_STYLE_MAP: [[u8; 3]; 11] = [
    [1, 1, 1],   // size1: [5, 5, 5]              \tiny
    [2, 1, 1],   // size2: [6, 5, 5]
    [3, 1, 1],   // size3: [7, 5, 5]              \scriptsize
    [4, 2, 1],   // size4: [8, 6, 5]              \footnotesize
    [5, 2, 1],   // size5: [9, 6, 5]              \small
    [6, 3, 1],   // size6: [10, 7, 5]             \normalsize
    [7, 4, 2],   // size7: [12, 8, 6]             \large
    [8, 6, 3],   // size8: [14.4, 10, 7]          \Large
    [9, 7, 6],   // size9: [17.28, 12, 10]        \LARGE
    [10, 8, 7],  // size10: [20.74, 14.4, 12]     \huge
    [11, 10, 9], // size11: [24.88, 20.74, 17.28] \HUGE
];

const SIZE_MULTIPLIERS: [f64; 11] = [0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.2, 1.44, 1.728, 2.074, 2.488];

/// The font size of a KaTeX size in em of `\normalsize`.
pub fn size_multiplier(size: u8) -> f64 {
    SIZE_MULTIPLIERS[usize::from(size) - 1]
}

fn size_at_style(size: u8, style: MathStyle) -> u8 {
    match style.size() {
        0 | 1 => size,
        style => SIZE_STYLE_MAP[usize::from(size) - 1][style - 1],
    }
}

/// The font a command like `\mathbf` or `\boldsymbol` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathFont {
    MathBf,
    MathRm,
    MathIt,
    MathNormal,
    MathSfIt,
    MathBb,
    MathCal,
    MathFrak,
    MathScr,
    MathSf,
    MathTt,
    BoldSymbol,
}

impl MathFont {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "mathbf" => Self::MathBf,
            "mathrm" => Self::MathRm,
            "mathit" => Self::MathIt,
            "mathnormal" => Self::MathNormal,
            "mathsfit" => Self::MathSfIt,
            "mathbb" => Self::MathBb,
            "mathcal" => Self::MathCal,
            "mathfrak" => Self::MathFrak,
            "mathscr" => Self::MathScr,
            "mathsf" => Self::MathSf,
            "mathtt" => Self::MathTt,
            "boldsymbol" => Self::BoldSymbol,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextFamily {
    Roman,
    SansSerif,
    Typewriter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextWeight {
    Medium,
    Bold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextShape {
    Upright,
    Italic,
}

/// Layout options passed through the layout tree, as KaTeX's `Options`.
#[derive(Debug, Clone, Copy)]
pub struct LayoutOptions {
    pub style: MathStyle,
    /// 1 to 11.
    pub size: u8,
    /// The size of the text around, which `style` makes smaller for scripts.
    pub text_size: u8,
    color: Option<Color>,
    phantom: bool,
    pub font: Option<MathFont>,
    pub family: Option<TextFamily>,
    pub weight: Option<TextWeight>,
    pub shape: Option<TextShape>,
}

impl LayoutOptions {
    pub fn new(display_mode: bool) -> Self {
        Self {
            style: if display_mode {
                MathStyle::Display
            } else {
                MathStyle::Text
            },
            size: BASE_SIZE,
            text_size: BASE_SIZE,
            color: None,
            phantom: false,
            font: None,
            family: None,
            weight: None,
            shape: None,
        }
    }

    pub fn metrics(&self) -> &'static MathConstants {
        get_global_metrics(match self.size {
            5.. => 0,
            3..=4 => 1,
            _ => 2,
        })
    }

    pub fn size_multiplier(&self) -> f64 {
        size_multiplier(self.size)
    }

    /// The color of what is built. None takes the color of what is around.
    pub fn color(&self) -> Option<Color> {
        if self.phantom {
            Some(Color::TRANSPARENT)
        } else {
            self.color
        }
    }

    pub fn with_style(&self, style: MathStyle) -> Self {
        if self.style == style {
            return *self;
        }
        Self {
            style,
            size: size_at_style(self.text_size, style),
            ..*self
        }
    }

    pub fn with_cramped_style(&self) -> Self {
        self.with_style(self.style.cramped())
    }

    pub fn with_size(&self, size: u8) -> Self {
        if self.size == size && self.text_size == size {
            return *self;
        }
        Self {
            style: self.style.text(),
            size,
            text_size: size,
            ..*self
        }
    }

    /// Like `with_style`, but in the size it has in `\normalsize`.
    pub fn with_base_style(&self, style: MathStyle) -> Self {
        let size = size_at_style(BASE_SIZE, style);
        if self.size == size && self.text_size == BASE_SIZE && self.style == style {
            return *self;
        }
        Self {
            style,
            size,
            ..*self
        }
    }

    /// Remove the effect of sizing changes such as \Huge.
    /// Keep the effect of the current style, such as \scriptstyle.
    pub fn with_base_sizing(&self) -> Self {
        Self {
            style: self.style.text(),
            size: match self.style.size() {
                2 => 3,
                3 => 1,
                _ => 6,
            },
            ..*self
        }
    }

    pub fn with_color(&self, color: Option<Color>) -> Self {
        Self { color, ..*self }
    }

    pub fn with_phantom(&self) -> Self {
        Self {
            phantom: true,
            ..*self
        }
    }

    pub fn with_font(&self, font: Option<MathFont>) -> Self {
        Self { font, ..*self }
    }

    pub fn with_text_family(&self, family: TextFamily) -> Self {
        Self {
            family: Some(family),
            font: None,
            ..*self
        }
    }

    pub fn with_text_weight(&self, weight: TextWeight) -> Self {
        Self {
            weight: Some(weight),
            font: None,
            ..*self
        }
    }

    pub fn with_text_shape(&self, shape: Option<TextShape>) -> Self {
        Self {
            shape,
            font: None,
            ..*self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_smaller() {
        let options = LayoutOptions::new(true);
        let script = options.with_style(MathStyle::Script);
        assert_eq!((script.size, script.size_multiplier()), (3, 0.7));
        let huge = options.with_size(11).with_style(MathStyle::Script);
        assert_eq!((huge.size, huge.size_multiplier()), (10, 2.074));
    }

    #[test]
    fn a_phantom_has_no_color() {
        let options = LayoutOptions::new(true).with_phantom();
        let red = options.with_color(Color::parse("red"));
        assert_eq!(red.color(), Some(Color::TRANSPARENT));
    }
}
