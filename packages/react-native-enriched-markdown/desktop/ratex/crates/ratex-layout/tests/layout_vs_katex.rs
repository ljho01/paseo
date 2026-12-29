use std::cell::Cell;

/// Integration tests comparing ratex-layout box dimensions against KaTeX.
///
/// They represent the strut ascent (height) and depth in em units for display mode. For everything
/// else about a formula there is `scripts/compare-pictures.mjs`, which needs a browser.
use ratex_font::FontId;
use ratex_layout::engine::Part;
use ratex_layout::{display_list, layout, DisplayList, LayoutOptions, Page, Shape};
use ratex_parser::parse_tree;
use ratex_types::Color;

const TOLERANCE: f64 = 0.0001;

fn check(input: &str, expected_height: f64, expected_depth: f64) {
    let ast = parse_tree(input, true).unwrap_or_else(|e| panic!("Parse error for `{input}`: {e}"));
    let formula = layout(&ast, &LayoutOptions::new(true), &Page::default()).unwrap();
    let (mut height, mut depth) = (0.0_f64, 0.0_f64);
    for part in &formula.parts {
        if let Part::Base(base) = part {
            height = height.max(base.height);
            depth = depth.max(base.depth);
        }
    }
    assert!(
        (height - expected_height).abs() < TOLERANCE,
        "`{input}` height: expected {expected_height:.5}, got {height:.5}"
    );
    assert!(
        (depth - expected_depth).abs() < TOLERANCE,
        "`{input}` depth: expected {expected_depth:.5}, got {depth:.5}"
    );
}

#[test]
fn heights_and_depths() {
    for (input, height, depth) in [
        ("x", 0.4306, 0.0),
        ("A", 0.6833, 0.0),
        ("1", 0.6444, 0.0),
        ("a+b", 0.6944, 0.0833),
        ("a+b=c", 0.6944, 0.0833),
        ("x^2", 0.8641, 0.0),
        ("x_i", 0.4306, 0.15),
        ("x^2_i", 0.8641, 0.247),
        ("\\frac{a}{b}", 1.1076, 0.686),
        ("\\frac{1}{2}", 1.3214, 0.686),
        ("\\frac{x+y}{z}", 1.2603, 0.686),
        ("\\frac{a^2}{b^2}", 1.4911, 0.686),
        ("\\sqrt{x}", 0.8492, 0.1908),
        ("\\sqrt{2}", 0.9561, 0.0839),
        ("\\sqrt{a+b}", 0.9394, 0.1006),
        ("\\sqrt{\\frac{a}{b}}", 1.5447, 0.8953),
        ("\\frac{\\sqrt{a}}{b}", 1.4773, 0.686),
        ("x^{x^2}", 1.0369, 0.0),
        ("\\frac{-b \\pm \\sqrt{b^2-4ac}}{2a}", 1.5904, 0.686),
        ("\\sum_{i=1}^{n} x_i", 1.6514, 1.2777),
        ("\\int_0^1 f(x)\\,dx", 1.5641, 0.9119),
        ("\\prod_{i=1}^{n} x_i", 1.6514, 1.2777),
        ("\\sum x", 1.05, 0.55),
        ("\\int x", 1.36, 0.8622),
        ("\\lim_{x\\to 0} \\frac{\\sin x}{x}", 1.3449, 0.7171),
        ("\\sum_{n=0}^{\\infty} a_n x^n", 1.6514, 1.2671),
        ("\\coprod_{i} A_i", 1.05, 1.2777),
        ("\\bigcap_{i} A_i", 1.05, 1.2777),
        ("\\bigcup_{i} A_i", 1.05, 1.2777),
        ("\\sin x", 0.6679, 0.0),
        ("\\cos^2 \\theta", 0.8641, 0.0),
        ("\\det A", 0.6944, 0.0),
        ("\\max S", 0.6833, 0.0),
        ("\\int\\limits_2^2 3", 2.1123, 1.5782),
        ("\\hat{x}", 0.6944, 0.0),
        ("\\bar{a}", 0.5678, 0.0),
        ("\\tilde{n}", 0.6679, 0.0),
        ("\\tilde{\\tilde{x}}", 0.9047, 0.0),
        ("\\hat{\\hat{x}}", 0.9579, 0.0),
        ("\\dot{y}", 0.6679, 0.1944),
        ("\\ddot{x}", 0.6679, 0.0),
        ("\\left( x \\right)", 0.75, 0.25),
        ("\\left( \\frac{a}{b} \\right)", 1.15, 0.686),
        ("\\left[ x^2 \\right]", 0.8641, 0.35),
        ("\\left\\{ a + b \\right\\}", 0.75, 0.25),
        ("\\left| x \\right|", 0.75, 0.25),
        ("\\left( \\sum_{i=1}^{n} x_i \\right)", 1.75, 1.2777),
        ("\\bigl( x \\bigr)", 0.85, 0.35),
        ("\\Bigl( x \\Bigr)", 1.15, 0.65),
        ("\\biggl( x \\biggr)", 1.45, 0.95),
        ("\\Biggl( x \\Biggr)", 1.75, 1.25),
        (
            "\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}",
            1.45,
            0.95,
        ),
        (
            "\\begin{bmatrix} 1 & 0 \\\\ 0 & 1 \\end{bmatrix}",
            1.45,
            0.95,
        ),
        ("\\begin{matrix} a & b \\\\ c & d \\end{matrix}", 1.45, 0.95),
        ("\\text{hello}", 0.6944, 0.0),
        ("\\mathrm{sin}", 0.6679, 0.0),
    ] {
        check(input, height, depth);
    }
}

fn display(input: &str) -> DisplayList {
    display_list(input, true, &Page::default()).unwrap()
}

/// The characters of the main fonts with their places.
fn characters(list: &DisplayList) -> Vec<(char, f32, f32)> {
    let characters = list.items.iter().filter_map(|item| match item.shape {
        Shape::Glyph {
            character, x, y, ..
        } => Some((character, x, y)),
        _ => None,
    });
    characters.collect()
}

#[test]
fn a_line_can_break_after_relations_and_operators() {
    let page = Page {
        font_size: 1000.0,
        ..Page::default()
    };
    let list = display_list("a+b=c", false, &page).unwrap();
    let widths: Vec<f32> = list.lines[0].bases.iter().map(|base| base.width).collect();
    // The space after an operator goes with it: 4 mu, 5 mu.
    assert_eq!(widths.len(), 3);
    assert!((widths[0] - (529.0 + 778.0 + 8000.0 / 18.0)).abs() < 0.1);
    assert!((widths[1] - (429.0 + 778.0 + 10000.0 / 18.0)).abs() < 0.1);
    // Each part starts at its own left.
    let starts = characters(&list);
    assert_eq!((starts[2].0, starts[2].1), ('b', 0.0));
}

#[test]
fn new_lines_go_below() {
    let list = display(r"a\\[1em]b");
    assert_eq!(list.lines.len(), 2);
    let [first, second] = [&list.lines[0], &list.lines[1]];
    assert_eq!(first.baseline, 0.0);
    // Its font size is 16 pixels.
    assert_eq!(second.baseline, first.below + 16.0 + second.above);
}

#[test]
fn a_tag_is_apart() {
    let list = display(r"x\tag{1}");
    let tag = list.tag.unwrap();
    assert_eq!(tag.base.items, 1..4);
    assert_eq!(tag.baseline, 0.0);
}

#[test]
fn equations_are_counted() {
    let page = Page {
        equations: Cell::new(6),
        ..Page::default()
    };
    let source = r"\begin{align}a&=b\\c&=d\nonumber\\e&=f\end{align}";
    let list = display_list(source, true, &page).unwrap();
    assert_eq!(page.equations.get(), 8);
    let tag = list.tag.unwrap();
    let digits: Vec<char> = characters(&DisplayList {
        items: list.items[tag.base.items].to_vec(),
        ..DisplayList::default()
    })
    .into_iter()
    .map(|(character, ..)| character)
    .collect();
    assert_eq!(digits, ['(', '7', ')', '(', '8', ')']);
}

#[test]
fn colors_and_what_has_none() {
    let list = display(r"a\textcolor{red}{b}\phantom{c}\phantom{\colorbox{lime}{$d$}}");
    let colors: Vec<_> = list.items.iter().map(|item| item.color).collect();
    assert_eq!(colors[..2], [None, Color::parse("red")]);
    // Of a box that is not to be seen KaTeX still shows the background.
    assert_eq!(list.items.len(), 3);
    assert!(matches!(
        list.items[2].shape,
        Shape::Frame { background, .. } if background == Color::parse("lime")
    ));
}

#[test]
fn characters_a_font_lacks_know_the_others_around_them() {
    let texts = |input: &str| -> Vec<(String, String, bool)> {
        let items = display(input).items;
        let texts = items.iter().filter_map(|item| match &item.shape {
            Shape::Text { text, .. } => {
                let [own, missing] = [&text.text, &text.missing].map(|text| text.to_string());
                Some((own, missing, text.is_last_font))
            }
            _ => None,
        });
        texts.collect()
    };
    let text = |own: &str, missing: &str, is_last_font| {
        (own.to_string(), missing.to_string(), is_last_font)
    };
    assert_eq!(
        texts(r"\text{a한 ✓}"),
        [text("한", "한✓", false), text("✓", "한✓", false)]
    );
    // A sign is of the script before it.
    assert_eq!(
        texts(r"\text{한 ✓ a ★}"),
        [
            text("한", "한✓", false),
            text("✓", "한✓", false),
            text("★", "★", false)
        ]
    );
    assert_eq!(texts(r"\texttt{한}"), [text("한", "한", true)]);
}

#[test]
fn fonts_follow_the_style_sheet() {
    let fonts = |input: &str| -> Vec<FontId> {
        let items = display(input).items;
        let fonts = items.iter().filter_map(|item| match &item.shape {
            Shape::Glyph { font, .. } => Some(*font),
            Shape::Text { text, .. } => Some(text.font),
            _ => None,
        });
        fonts.collect()
    };
    use FontId::*;
    assert_eq!(fonts(r"x1"), [MathItalic, MainRegular]);
    assert_eq!(fonts(r"\mathrm{mm}"), [MainRegular; 2]);
    assert_eq!(
        fonts(r"\boldsymbol{x\alpha 1}"),
        [MathBoldItalic, MathBoldItalic, MainBold]
    );
    assert_eq!(
        fonts(r"\text{\textbf{\textit{a}한}}"),
        [MainBoldItalic, MainBold]
    );
    assert_eq!(fonts(r"\sum\textstyle\sum"), [Size2Regular, Size1Regular]);
}

#[test]
fn what_katex_refuses() {
    let error = |input: &str| display_list(input, false, &Page::default()).unwrap_err();
    assert!(!error(r"\frac{1").is_internal);
    // KaTeX fails on these where it does not mean to, and nothing is laid out at all.
    assert!(error(r"\text{\texttt{\textbf{a}}}").is_internal);
}
