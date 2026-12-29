//! Builds the tree of boxes for a parsed formula.
//!
//! Follows KaTeX's `buildHTML.ts`, `buildCommon.ts` and the `htmlBuilder` of each function, with
//! the same names where Rust allows it.

use ratex_font::{
    get_char_metrics_for_mode, get_symbol, is_wide_character, wide_character_font, CharMetrics,
    FontId, SymbolFont,
};
use ratex_parser::parse_node::{AlignSpec, ArrayTag, Measurement, Mode, ParseNode, StyleStr};
use ratex_parser::{ParseError, ParseResult};
use ratex_types::{script_from_codepoint, Color, MathStyle, UnicodeScript};
use smol_str::{SmolStr, SmolStrBuilder};
use std::collections::HashSet;

use crate::delimiter::{make_root_image, Delimiters};
use crate::katex_svg::{hide_tail_svg, phase_path, static_svg, static_svg_size, stretchy_svg};
use crate::layout_box::{
    Align, BoxContent, CdLabel, Flags, Graphic, Lap, LapSide, LayoutBox, MathClass, Run, Separator,
    Symbol,
};
use crate::layout_options::{LayoutOptions, MathFont, TextFamily, TextShape, TextWeight};
use crate::spacing::atom_spacing;
use crate::units::{length, written};
use crate::vbox::{make_shifted_vlist, make_vlist, VListElem, VListItem, VListPosition};
use crate::Page;

/// A size in a formula is at most this many em, `maxSize` in KaTeX's settings.
const MAX_SIZE: f64 = 20.0;

// ── Symbols ─────────────────────────────────────────────────────────────

// The classes a symbol gets for its font. Neighbors only become one run of text if they agree, so
// classes that lead to the same font are still different.
pub const NO_FONT_CLASS: u32 = 0;
const TEXT_RM: u32 = 1;
const TEXT_SF: u32 = 1 << 1;
const TEXT_TT: u32 = 1 << 2;
const TEXT_BF: u32 = 1 << 3;
const TEXT_MD: u32 = 1 << 4;
const TEXT_IT: u32 = 1 << 5;
const TEXT_UP: u32 = 1 << 6;
const AMS_RM: u32 = 1 << 7;
const MATH_NORMAL: u32 = 1 << 8;
const SMALL_OP: u32 = 1 << 9;
const LARGE_OP: u32 = 1 << 10;
/// Classes KaTeX adds without a name. They do count: a lone "mord" is not put together with the
/// next.
const TEXT: u32 = 1 << 11;
/// A font of `MathFont`, from here on.
const MATH_FONT: u32 = 1 << 16;
/// A mathematical alphanumeric symbol, by its font, from here on.
const WIDE: u32 = 1 << 24;

/// Whether the style sheet names a family for one of these classes, and so no other one after it.
pub fn names_family(font_classes: u32) -> bool {
    const FAMILIES: u32 = TEXT_RM | TEXT_SF | TEXT_TT | AMS_RM | MATH_NORMAL | SMALL_OP | LARGE_OP;
    font_classes & FAMILIES != 0
        || (font_classes >= MATH_FONT && font_classes != math_font_class(MathFont::MathRm))
}

const fn math_font_class(font: MathFont) -> u32 {
    match font {
        MathFont::MathNormal => MATH_NORMAL,
        font => MATH_FONT * (1 + font as u32),
    }
}

fn font_mode(mode: Mode) -> ratex_font::Mode {
    match mode {
        Mode::Math => ratex_font::Mode::Math,
        Mode::Text => ratex_font::Mode::Text,
    }
}

/// The character that is drawn for a symbol, and its measures in a font.
fn lookup_symbol(value: &str, font: FontId, mode: Mode) -> (Option<char>, Option<CharMetrics>) {
    let replacement = get_symbol(value, font_mode(mode)).and_then(|info| info.codepoint);
    let metrics = replacement
        .or_else(|| value.chars().next())
        .and_then(|ch| get_char_metrics_for_mode(font, u32::from(ch), mode == Mode::Text));
    (replacement, metrics)
}

/// Makes a symbol in the font whose measures it has, and in the one the style sheet gives it.
/// Without options it has the font size of what is around it.
pub fn make_symbol(
    value: &str,
    metrics_font: FontId,
    font: FontId,
    mode: Mode,
    options: Option<&LayoutOptions>,
    class: Option<MathClass>,
    font_classes: u32,
) -> LayoutBox {
    let (replacement, metrics) = lookup_symbol(value, metrics_font, mode);
    let text = replacement.map_or_else(
        || SmolStr::new(value),
        |ch| SmolStr::new(ch.encode_utf8(&mut [0; 4])),
    );
    // A browser drops a space that nothing is next to, which only an empty arrow of {CD} has.
    let text = if text == " " {
        SmolStr::default()
    } else {
        text
    };
    let mut symbol = Symbol::new(text, font, font_classes);
    let mut node = LayoutBox {
        class,
        ..LayoutBox::default()
    };
    if let Some(metrics) = metrics {
        symbol.skew = metrics.skew;
        symbol.width = metrics.width;
        node.height = metrics.height;
        node.depth = metrics.depth;
        let is_mathit = options.is_some_and(|options| options.font == Some(MathFont::MathIt));
        if mode == Mode::Math && !is_mathit {
            node.italic = metrics.italic;
        }
    }
    node.content = BoxContent::Symbol(symbol);
    if let Some(options) = options {
        node.max_font_size = options.size_multiplier();
        if options.style.is_tight() {
            node.flags.insert(Flags::TIGHT);
        }
        node.color = options.color();
    }
    node
}

/// Makes a symbol in Main-Regular or AMS-Regular.
/// Used for rel, bin, open, close, inner, and punct.
fn mathsym(
    value: &str,
    mode: Mode,
    options: &LayoutOptions,
    class: Option<MathClass>,
) -> LayoutBox {
    use FontId::{AmsRegular, MainBold, MainRegular};
    // Decide what font to render the symbol in by its entry in the symbols
    // table.
    // Have to special case when the value = \ because the \ is used as a
    // textord in unsupported command errors but cannot be parsed as a regular
    // text ordinal and is therefore not present as a symbol in the symbols
    // table for text, as well as a special case for boldsymbol because it
    // can be used for bold + and -
    let (font, classes) = if options.font == Some(MathFont::BoldSymbol)
        && lookup_symbol(value, MainBold, mode).1.is_some()
    {
        (MainBold, math_font_class(MathFont::MathBf))
    } else if get_symbol(value, font_mode(mode)).is_none_or(|info| info.font == SymbolFont::Main) {
        (MainRegular, NO_FONT_CLASS)
    } else {
        (AmsRegular, AMS_RM)
    };
    make_symbol(value, font, font, mode, Some(options), class, classes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrdKind {
    MathOrd,
    TextOrd,
}

fn math_font_id(font: MathFont) -> FontId {
    match font {
        MathFont::MathBf => FontId::MainBold,
        MathFont::MathRm => FontId::MainRegular,
        MathFont::MathIt => FontId::MainItalic,
        MathFont::MathNormal | MathFont::BoldSymbol => FontId::MathItalic,
        MathFont::MathSfIt => FontId::SansSerifItalic,
        MathFont::MathBb => FontId::AmsRegular,
        MathFont::MathCal => FontId::CaligraphicRegular,
        MathFont::MathFrak => FontId::FrakturRegular,
        MathFont::MathScr => FontId::ScriptRegular,
        MathFont::MathSf => FontId::SansSerifRegular,
        MathFont::MathTt => FontId::TypewriterRegular,
    }
}

/// The classes of a text font, and the font. There is none for some of the combinations, for which
/// KaTeX fails when it looks for the measures.
fn text_font(family: &'static str, options: &LayoutOptions) -> ParseResult<(FontId, u32)> {
    let is_bold = options.weight == Some(TextWeight::Bold);
    let is_italic = options.shape == Some(TextShape::Italic);
    let style = match (is_bold, is_italic) {
        (true, true) => "BoldItalic",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (false, false) => "Regular",
    };
    let name = format!("{family}-{style}");
    let font = FontId::parse(&name)
        .ok_or_else(|| ParseError::internal(format!("Font metrics not found for font: {name}.")))?;
    let weight = options.weight.map_or(0, |weight| match weight {
        TextWeight::Bold => TEXT_BF,
        TextWeight::Medium => TEXT_MD,
    });
    let shape = options.shape.map_or(0, |shape| match shape {
        TextShape::Italic => TEXT_IT,
        TextShape::Upright => TEXT_UP,
    });
    Ok((font, TEXT | weight | shape))
}

/// Makes a "mathord" or "textord" in the font of the options.
fn make_ord(
    text: &str,
    mode: Mode,
    options: &LayoutOptions,
    kind: OrdKind,
) -> ParseResult<LayoutBox> {
    let symbol = |metrics_font: FontId, font: FontId, classes: u32| {
        let class = Some(MathClass::Ord);
        make_symbol(
            text,
            metrics_font,
            font,
            mode,
            Some(options),
            class,
            classes,
        )
    };
    let first = text.chars().next().unwrap_or_default();
    let wide_font = if is_wide_character(first) {
        wide_character_font(first)
            .map_err(|_| ParseError::msg(format!("Unsupported character: {first}")))?
    } else {
        None
    };
    if let Some(font) = wide_font {
        let drawn = match mode {
            Mode::Math => font.math,
            Mode::Text => font.text,
        };
        return Ok(symbol(
            font.metrics,
            drawn,
            WIDE * (1 + font.metrics as u32),
        ));
    }

    let has_metrics = |font: FontId| lookup_symbol(text, font, mode).1.is_some();
    // Text with a font of its own, or in a math font.
    let own_font = match (options.font, options.family) {
        (Some(MathFont::BoldSymbol), _) => {
            Some(
                if kind != OrdKind::TextOrd && has_metrics(FontId::MathBoldItalic) {
                    (
                        FontId::MathBoldItalic,
                        math_font_class(MathFont::BoldSymbol),
                    )
                } else {
                    // Some glyphs do not exist in Math-BoldItalic so we need to use
                    // Main-Bold instead.
                    (FontId::MainBold, math_font_class(MathFont::MathBf))
                },
            )
        }
        (Some(font), _) => Some((math_font_id(font), math_font_class(font))),
        (None, Some(family)) if mode == Mode::Text => {
            let (name, class) = match family {
                TextFamily::Roman => ("Main", TEXT_RM),
                TextFamily::SansSerif => ("SansSerif", TEXT_SF),
                TextFamily::Typewriter => ("Typewriter", TEXT_TT),
            };
            let (font, classes) = text_font(name, options)?;
            Some((font, class | classes))
        }
        _ => None,
    };
    if let Some((font, classes)) = own_font {
        if has_metrics(font) {
            return Ok(symbol(font, font, classes));
        }
        let is_ligature = matches!(text, "--" | "---" | "``" | "''");
        if is_ligature && font == FontId::TypewriterRegular {
            // Deconstruct ligatures in monospace fonts (\texttt, \tt).
            let parts = text.char_indices().map(|(index, ch)| {
                make_symbol(
                    &text[index..index + ch.len_utf8()],
                    font,
                    font,
                    mode,
                    Some(options),
                    Some(MathClass::Ord),
                    classes,
                )
            });
            return Ok(LayoutBox::fragment(parts.collect()));
        }
    }

    // Makes a symbol in the default font for mathords and textords.
    if kind == OrdKind::MathOrd {
        return Ok(symbol(FontId::MathItalic, FontId::MathItalic, MATH_NORMAL));
    }
    let info = get_symbol(text, font_mode(mode));
    if info.is_some_and(|info| info.font == SymbolFont::Ams) {
        let (font, classes) = text_font("AMS", options)?;
        Ok(symbol(font, font, AMS_RM | classes))
    } else {
        let (font, classes) = text_font("Main", options)?;
        Ok(symbol(font, font, classes))
    }
}

/// The script whose class KaTeX gives a symbol, by its first character.
fn script(symbol: &Symbol) -> Option<UnicodeScript> {
    script_from_codepoint(symbol.text.chars().next()?.into())
}

/// Returns true if subsequent symbol nodes have the same classes, skew, maxFont, and styles.
fn can_combine(prev: &LayoutBox, next: &LayoutBox) -> bool {
    let (Some(prev_symbol), Some(next_symbol)) = (prev.symbol(), next.symbol()) else {
        return false;
    };
    let classes = |node: &LayoutBox, symbol: &Symbol| {
        // What KaTeX adds without a name does not count here.
        let font_classes = symbol.font_classes & !TEXT;
        (
            node.class,
            node.flags,
            node.resize,
            font_classes,
            script(symbol),
        )
    };
    if classes(prev, prev_symbol) != classes(next, next_symbol)
        || prev_symbol.skew != next_symbol.skew
        || prev.max_font_size != next.max_font_size
        || (prev.italic != 0.0 && prev_symbol.font_classes == MATH_NORMAL)
        || prev.color != next.color
        || prev.offset != next.offset
    {
        return false;
    }
    // If prev and next both are just "mbin"s or "mord"s we don't combine them
    // so that the proper spacing can be preserved.
    let is_alone = prev_symbol.font_classes == NO_FONT_CLASS
        && script(prev_symbol).is_none()
        && prev.flags == Flags::default()
        && prev.resize.is_none();
    !(is_alone && matches!(prev.class, Some(MathClass::Bin | MathClass::Ord)))
}

/// Combine consecutive symbol nodes into a single one. Note: this mutates the argument.
fn try_combine_chars(nodes: &mut Vec<LayoutBox>) {
    combine_chars(nodes, can_combine);
}

/// Symbols that have no element of their own are one piece of text to a browser.
fn join_text(nodes: &mut Vec<LayoutBox>) {
    let is_text = LayoutBox::is_bare_text;
    combine_chars(nodes, |prev, next| is_text(prev) && is_text(next));
}

fn combine_chars(nodes: &mut Vec<LayoutBox>, is_same: impl Fn(&LayoutBox, &LayoutBox) -> bool) {
    let mut kept = 0;
    let mut index = 0;
    while index < nodes.len() {
        let mut end = index + 1;
        while end < nodes.len() && is_same(&nodes[end - 1], &nodes[end]) {
            end += 1;
        }
        if end > index + 1 {
            let mut text = SmolStrBuilder::new();
            let run = &nodes[index..end];
            run.iter()
                .filter_map(LayoutBox::symbol)
                .for_each(|symbol| text.push_str(&symbol.text));
            let height = run.iter().fold(0.0_f64, |max, node| max.max(node.height));
            let depth = run.iter().fold(0.0_f64, |max, node| max.max(node.depth));
            // Use the last character's italic correction, since we use
            // it to add padding to the right of the span created from
            // the combined characters.
            let italic = run[run.len() - 1].italic;
            let first = &mut nodes[index];
            (first.height, first.depth, first.italic) = (height, depth, italic);
            if let BoxContent::Symbol(symbol) = &mut first.content {
                symbol.text = text.finish();
            }
        }
        nodes.swap(kept, index);
        kept += 1;
        index = end;
    }
    nodes.truncate(kept);
    share_missing(nodes);
}

/// A browser sets neighbors in one font together, a script at a time, and asks for a font for all
/// that this one lacks there.
fn share_missing(nodes: &mut [LayoutBox]) {
    let font = |node: &LayoutBox| {
        let symbol = node.symbol()?;
        let is_last = names_family(symbol.font_classes);
        Some((symbol.font, is_last, node.max_font_size))
    };
    let are_together =
        |prev: &LayoutBox, next: &LayoutBox| font(prev).is_some() && font(prev) == font(next);
    for group in nodes.chunk_by_mut(are_together) {
        let symbols = || group.iter().filter_map(LayoutBox::symbol);
        let lacks = |symbol: &Symbol| {
            let mut runs = symbol.runs();
            !symbol.text.is_ascii() && runs.any(|run| matches!(run, Run::Fallback(..)))
        };
        if !symbols().any(lacks) {
            continue;
        }
        let mut last_script = None;
        let mut seen = HashSet::new();
        let mut stretches = vec![String::new()];
        // For each symbol, where the stretches in it end.
        let mut ends = Vec::with_capacity(group.len());
        for symbol in symbols() {
            let mut own_ends = Vec::new();
            let mut offset = 0;
            for run in symbol.runs() {
                let mut buffer = [0; 4];
                let (text, is_missing) = match run {
                    Run::Glyph(ch, _) => (&*ch.encode_utf8(&mut buffer), false),
                    Run::Fallback(_, text) => (text, true),
                };
                for ch in text.chars() {
                    let script = script_of(ch);
                    if script.is_some() && last_script.is_some() && script != last_script {
                        own_ends.push((offset, stretches.len() - 1));
                        stretches.push(String::new());
                    }
                    last_script = script.or(last_script);
                    let index = stretches.len() - 1;
                    if is_missing && seen.insert((index, ch)) {
                        stretches[index].push(ch);
                    }
                    offset += ch.len_utf8();
                }
            }
            own_ends.push((offset, stretches.len() - 1));
            ends.push(own_ends);
        }
        let stretches: Vec<SmolStr> = stretches.into_iter().map(SmolStr::from).collect();
        for (node, ends) in group.iter_mut().zip(ends) {
            if let BoxContent::Symbol(symbol) = &mut node.content {
                let missing = ends
                    .iter()
                    .map(|&(end, index)| (end, stretches[index].clone()));
                symbol.missing = missing.collect();
            }
        }
    }
}

/// Which script a letter is of. Signs are of the one before them.
fn script_of(ch: char) -> Option<u32> {
    const OTHERS: u32 = 1 << 8;
    ch.is_alphabetic().then(|| match u32::from(ch) {
        ..0x250 => 0,
        code => match script_from_codepoint(code) {
            Some(script) => 1 + script as u32,
            None => OTHERS + code / 256,
        },
    })
}

// ── Sizes ───────────────────────────────────────────────────────────────

/// Convert a size to em of the current style and size.
fn calculate_size(size: &Measurement, options: &LayoutOptions) -> f64 {
    let points = match size.unit.as_str() {
        "pt" => 1.0,
        "mm" => 7227.0 / 2540.0,
        "cm" => 7227.0 / 254.0,
        "in" => 72.27,
        "bp" | "px" => 803.0 / 800.0,
        "pc" => 12.0,
        "dd" => 1238.0 / 1157.0,
        "cc" => 14856.0 / 1157.0,
        "nd" => 685.0 / 642.0,
        "nc" => 1370.0 / 107.0,
        "sp" => 1.0 / 65536.0,
        _ => 0.0,
    };
    let scale = if points > 0.0 {
        points / options.metrics().pt_per_em / options.size_multiplier()
    } else if size.unit == "mu" {
        // `mu` units scale with scriptstyle/scriptscriptstyle.
        options.metrics().css_em_per_mu()
    } else {
        // Other relative units always refer to the *textstyle* font
        // in the current size.
        let unit_options = if options.style.is_tight() {
            options.with_style(options.style.text())
        } else {
            *options
        };
        let metrics = unit_options.metrics();
        let scale = match size.unit.as_str() {
            "ex" => metrics.x_height,
            _ => metrics.quad,
        };
        scale * unit_options.size_multiplier() / options.size_multiplier()
    };
    (size.number * scale).min(MAX_SIZE)
}

fn math_style(style: StyleStr) -> MathStyle {
    match style {
        StyleStr::Display => MathStyle::Display,
        StyleStr::Text => MathStyle::Text,
        StyleStr::Script => MathStyle::Script,
        StyleStr::Scriptscript => MathStyle::ScriptScript,
    }
}

// ── The formula as a whole ──────────────────────────────────────────────

/// A formula in the parts a browser breaks lines between.
#[derive(Debug, Default)]
pub struct Formula {
    pub parts: Vec<Part>,
    /// The \tag or the numbers of the equations.
    pub tag: Option<LayoutBox>,
}

#[derive(Debug)]
pub enum Part {
    Base(LayoutBox),
    /// A new line, and the space before it in physical pixels.
    NewLine(f64),
}

/// Lay out a parse tree.
pub fn layout(tree: &[ParseNode], options: &LayoutOptions, page: &Page) -> ParseResult<Formula> {
    let builder = Builder { page };
    // Strip off outer tag wrapper for processing below.
    let (tree, tag) = match tree {
        [ParseNode::Tag { body, tag, .. }] => (&body[..], Some(tag)),
        tree => (tree, None),
    };
    // Build the expression contained in the tree
    let mut expression = builder.build_expression(tree, options, Surroundings::Root)?;
    let mut formula = Formula::default();
    if expression.len() == 2 && expression[1].flags.contains(Flags::TAG) {
        // An environment with automatic equation numbers, e.g. {gather}.
        formula.tag = expression.pop();
    }

    // Create one base node for each chunk between potential line breaks.
    // The TeXBook [p.173] says "A formula will be broken only after a
    // relation symbol like $=$ or $<$ or $\rightarrow$, or after a binary
    // operation symbol like $+$ or $-$ or $\times$, where the relation or
    // binary operation is on the ``outer level'' of the formula."
    let mut parts = Vec::new();
    let finish = |parts: &mut Vec<LayoutBox>, formula: &mut Formula| {
        if !parts.is_empty() {
            let children = std::mem::take(parts);
            let base = LayoutBox::span(None, children, Some(options));
            formula.parts.push(Part::Base(base));
        }
    };
    let mut nodes = expression.into_iter().peekable();
    while let Some(node) = nodes.next() {
        if let BoxContent::NewLine(space) = node.content {
            // Write the line except the newline
            finish(&mut parts, &mut formula);
            let space = length(space, node.font(page.font()));
            formula.parts.push(Part::NewLine(space));
            continue;
        }
        let breaks = matches!(node.class, Some(MathClass::Bin | MathClass::Rel))
            || node.flags.contains(Flags::ALLOW_BREAK);
        parts.push(node);
        if !breaks {
            continue;
        }
        // Put any post-operator glue on same line as operator.
        // Watch for \nobreak along the way, and stop at \newline.
        let mut no_break = false;
        while let Some(space) = nodes.next_if(|node| {
            node.flags.contains(Flags::SPACE) && !matches!(node.content, BoxContent::NewLine(_))
        }) {
            no_break |= space.flags.contains(Flags::NO_BREAK);
            parts.push(space);
        }
        // Don't allow break if \nobreak among the post-operator glue.
        if !no_break {
            finish(&mut parts, &mut formula);
        }
    }
    finish(&mut parts, &mut formula);

    // Now, if there was a tag, build it too and append it as a final child.
    if let Some(tag) = tag {
        let children = builder.build_expression(tag, options, Surroundings::REAL)?;
        let mut tag = LayoutBox::span(None, children, Some(options));
        // Its strut is as high as the formula, so that the two are level.
        let bases = || {
            formula.parts.iter().filter_map(|part| match part {
                Part::Base(base) => Some(base),
                Part::NewLine(_) => None,
            })
        };
        tag.height = bases().fold(0.0, |height, base| base.height.max(height));
        tag.depth = bases().fold(0.0, |depth, base| base.depth.max(depth));
        formula.tag = Some(tag);
    }
    Ok(formula)
}

/// What is around an expression, for the spacing at its ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Surroundings {
    /// The expression goes on: its parts end up in the one around it, which adds the spacing.
    Partial,
    Real {
        before: Option<MathClass>,
        after: Option<MathClass>,
    },
    Root,
}

impl Surroundings {
    const REAL: Self = Self::Real {
        before: None,
        after: None,
    };
}

struct Builder<'a> {
    page: &'a Page<'a>,
}

impl Builder<'_> {
    /// Take a list of nodes, build them in order, and return a list of the built
    /// nodes. Fragments are flattened into their contents, so the
    /// returned list contains no fragments.
    fn build_expression(
        &self,
        expression: &[ParseNode],
        options: &LayoutOptions,
        surroundings: Surroundings,
    ) -> ParseResult<Vec<LayoutBox>> {
        // Parse expressions into `groups`.
        let mut groups = Vec::with_capacity(expression.len());
        for node in expression {
            let mut output = self.build_group(Some(node), options)?;
            match &mut output.content {
                BoxContent::Fragment(children) => groups.append(children),
                _ => groups.push(output),
            }
        }

        // Combine consecutive domTree.symbolNodes into a single symbolNode.
        try_combine_chars(&mut groups);

        // If `expression` is a partial group, let the parent handle spacings
        // to avoid processing groups multiple times.
        let (before, after) = match surroundings {
            Surroundings::Partial => return Ok(groups),
            Surroundings::Real { before, after } => (before, after),
            Surroundings::Root => (None, None),
        };
        let is_root = surroundings == Surroundings::Root;
        let is_space = |node: &LayoutBox| node.flags.contains(Flags::SPACE);
        let is_new_line =
            |node: &LayoutBox| is_root && matches!(node.content, BoxContent::NewLine(_));

        let glue_options = match expression {
            [ParseNode::Sizing { size, .. }] => options.with_size(*size),
            [ParseNode::Styling { style, .. }] => options.with_style(math_style(*style)),
            _ => *options,
        };

        // Before determining what spaces to insert, perform bin cancellation.
        // Binary operators change to ordinary symbols in some contexts.
        let mut prev: Option<usize> = None;
        for index in 0..groups.len() {
            if is_new_line(&groups[index]) {
                prev = None;
            }
            if is_space(&groups[index]) {
                continue;
            }
            use MathClass::{Bin, Close, Op, Open, Ord, Punct, Rel};
            let class = groups[index].class;
            let prev_class = prev.map(|prev| groups[prev].class);
            // At the start there is `before`, or "leftmost" if there is none.
            let starts = prev.is_none() && matches!(before, None | Some(Open));
            if prev_class == Some(Some(Bin)) && matches!(class, Some(Rel | Close | Punct)) {
                groups[prev.unwrap_or_default()].class = Some(Ord);
            } else if class == Some(Bin)
                && (starts || matches!(prev_class, Some(Some(Bin | Open | Rel | Op | Punct))))
            {
                groups[index].class = Some(Ord);
            }
            prev = Some(index);
        }
        if let Some(last) = prev.map(|prev| &mut groups[prev]) {
            // At the end there is `after`, or "rightmost" if there is none.
            if last.class == Some(MathClass::Bin) && matches!(after, None | Some(MathClass::Close))
            {
                last.class = Some(MathClass::Ord);
            }
        }

        // Insert the space between two atoms, right before the second.
        let glue = |left: Option<MathClass>, right: Option<MathClass>, is_tight: bool| {
            let space = atom_spacing(left?, right?, is_tight)?;
            let em = space * glue_options.metrics().css_em_per_mu();
            Some(make_glue(em, &glue_options))
        };
        let mut spaced = Vec::with_capacity(groups.len() * 2);
        let mut prev_class = before;
        for node in groups {
            if is_new_line(&node) {
                prev_class = None;
            }
            if !is_space(&node) {
                let is_tight = node.flags.contains(Flags::TIGHT);
                spaced.extend(glue(prev_class, node.class, is_tight));
                prev_class = node.class;
            }
            spaced.push(node);
        }
        spaced.extend(glue(prev_class, after, options.style.is_tight()));
        Ok(spaced)
    }

    /// The function that takes a node as input, and dispatches to the correct function to build
    /// it. With base options the result has the size that they have around it.
    fn build_group(
        &self,
        group: Option<&ParseNode>,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        match group {
            Some(group) => self.build_node(group, options),
            None => Ok(LayoutBox::span(None, Vec::new(), None)),
        }
    }

    /// Build a group in other options than what is around it.
    fn build_sized_group(
        &self,
        group: Option<&ParseNode>,
        options: &LayoutOptions,
        base_options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        let node = self.build_group(group, options)?;
        // If the size changed between the parent and the current group, account
        // for that size difference.
        if group.is_none() || options.size == base_options.size {
            return Ok(node);
        }
        let mut sized = LayoutBox::span(None, vec![node], Some(options));
        sized.resize = Some((base_options.size, options.size));
        let multiplier = options.size_multiplier() / base_options.size_multiplier();
        sized.height *= multiplier;
        sized.depth *= multiplier;
        Ok(sized)
    }

    fn build_node(&self, group: &ParseNode, options: &LayoutOptions) -> ParseResult<LayoutBox> {
        let partial = |body: &[ParseNode], options: &LayoutOptions| {
            self.build_expression(body, options, Surroundings::Partial)
                .map(LayoutBox::fragment)
        };
        let real = |body: &[ParseNode], options: &LayoutOptions| {
            self.build_expression(body, options, Surroundings::REAL)
        };
        let ord = |children: Vec<LayoutBox>, options: &LayoutOptions| {
            LayoutBox::span(Some(MathClass::Ord), children, Some(options))
        };
        Ok(match group {
            ParseNode::Atom {
                mode, family, text, ..
            } => {
                use ratex_parser::parse_node::AtomFamily;
                let class = match family {
                    AtomFamily::Bin => MathClass::Bin,
                    AtomFamily::Close => MathClass::Close,
                    AtomFamily::Inner => MathClass::Inner,
                    AtomFamily::Open => MathClass::Open,
                    AtomFamily::Punct => MathClass::Punct,
                    AtomFamily::Rel => MathClass::Rel,
                };
                mathsym(text, *mode, options, Some(class))
            }
            ParseNode::MathOrd { mode, text, .. } => {
                make_ord(text, *mode, options, OrdKind::MathOrd)?
            }
            ParseNode::TextOrd { mode, text, .. } => {
                make_ord(text, *mode, options, OrdKind::TextOrd)?
            }
            ParseNode::SpacingNode { mode, text, .. } => build_spacing(text, *mode, options)?,
            ParseNode::OrdGroup {
                body, semisimple, ..
            } => {
                if *semisimple == Some(true) {
                    partial(body, options)?
                } else {
                    ord(real(body, options)?, options)
                }
            }
            ParseNode::SupSub { base, sup, sub, .. } => {
                self.build_supsub(base.as_deref(), sup.as_deref(), sub.as_deref(), options)?
            }
            ParseNode::GenFrac { .. } => self.build_genfrac(group, options)?,
            ParseNode::Sqrt { body, index, .. } => {
                self.build_sqrt(body, index.as_deref(), options)?
            }
            ParseNode::Accent { .. } => self.build_accent(group, None, options)?,
            ParseNode::AccentUnder { label, base, .. } => {
                self.build_accent_under(label, base, options)?
            }
            ParseNode::Op { .. } => self.build_op(group, None, options)?,
            ParseNode::OperatorName { body, .. } => {
                self.build_operator_name(body, None, options)?
            }
            ParseNode::Font { font, body, .. } => {
                let font = MathFont::parse(font).or(options.font);
                self.build_node(body, &options.with_font(font))?
            }
            ParseNode::Text { body, font, .. } => {
                let options = text_options(font.as_deref(), options);
                ord(real(body, &options)?, &options)
            }
            ParseNode::Color { color, body, .. } => {
                partial(body, &options.with_color(Color::parse(color)))?
            }
            ParseNode::Styling {
                style,
                reset_font,
                body,
                ..
            } => {
                let mut new_options = options.with_style(math_style(*style));
                if *reset_font {
                    new_options.font = None;
                }
                self.build_sizing(body, &new_options, options)?
            }
            ParseNode::Sizing { size, body, .. } => {
                // Handle sizing operators like \Huge. Real TeX doesn't actually allow
                // these functions inside of math expressions, so we do some special
                // handling.
                self.build_sizing(body, &options.with_size(*size), options)?
            }
            ParseNode::DelimSizing {
                size,
                mclass,
                delim,
                mode,
                ..
            } => {
                let class = MathClass::parse(mclass);
                if delim == "." {
                    // Empty delimiters still count as elements, even though they don't
                    // show anything.
                    LayoutBox::span(class, Vec::new(), None)
                } else {
                    // Use delimiter.sizedDelim to generate the delimiter.
                    self.delimiters(options, *mode, class).sized(delim, *size)?
                }
            }
            ParseNode::LeftRight { .. } => self.build_left_right(group, options)?,
            ParseNode::Middle { mode, delim, .. } => {
                if delim == "." {
                    make_null_delimiter(options, None)
                } else {
                    let mut middle = self.delimiters(options, *mode, None).sized(delim, 1)?;
                    middle.middle = Some(Box::new((delim.clone(), *options)));
                    middle
                }
            }
            ParseNode::Overline { body, .. } => {
                // Overlines are handled in the TeXbook pg 443, Rule 9.
                // Build the inner group in the cramped style.
                let inner = self.build_node(body, &options.with_cramped_style())?;
                let rule = options.metrics().default_rule_thickness;
                let list = make_vlist(
                    VListPosition::FirstBaseline,
                    vec![
                        inner.into(),
                        VListItem::Kern(3.0 * rule),
                        self.make_line(rule, false, options).into(),
                        VListItem::Kern(rule),
                    ],
                );
                ord(vec![list], options)
            }
            ParseNode::Underline { body, .. } => {
                // Underlines are handled in the TeXbook pg 443, Rule 10.
                let inner = self.build_node(body, options)?;
                let rule = options.metrics().default_rule_thickness;
                let list = make_vlist(
                    VListPosition::Top(inner.height),
                    vec![
                        VListItem::Kern(rule),
                        self.make_line(rule, false, options).into(),
                        VListItem::Kern(3.0 * rule),
                        inner.into(),
                    ],
                );
                ord(vec![list], options)
            }
            ParseNode::Rule {
                shift,
                width,
                height,
                ..
            } => {
                let shift = shift
                    .as_ref()
                    .map_or(0.0, |shift| calculate_size(shift, options));
                let width = calculate_size(width, options);
                let height = calculate_size(height, options);
                LayoutBox {
                    class: Some(MathClass::Ord),
                    height: height + shift,
                    depth: -shift,
                    // Font size is the number large enough that the browser will
                    // reserve at least `absHeight` space above the baseline.
                    // The 1.125 factor was empirically determined
                    max_font_size: height * 1.125 * options.size_multiplier(),
                    offset: [0.0, -shift],
                    ..LayoutBox::leaf(BoxContent::Rule(width, height), options)
                }
            }
            ParseNode::Kern { dimension, .. } => {
                make_glue(calculate_size(dimension, options), options)
            }
            ParseNode::Phantom { body, .. } => partial(body, &options.with_phantom())?,
            ParseNode::VPhantom { body, .. } => {
                let inner = self.build_node(body, &options.with_phantom())?;
                make_lap(LapSide::Right, false, inner, options)
            }
            ParseNode::Smash {
                body,
                smash_height,
                smash_depth,
                ..
            } => self.build_smash(body, *smash_height, *smash_depth, options)?,
            ParseNode::MClass { mclass, body, .. } => {
                let class = MathClass::parse(mclass);
                LayoutBox::span(class, real(body, options)?, Some(options))
            }
            ParseNode::Array { .. } => self.build_array(group, options)?,
            ParseNode::Cr { new_line, size, .. } => {
                let space = size
                    .as_ref()
                    .map_or(0.0, |size| calculate_size(size, options));
                if *new_line {
                    LayoutBox {
                        flags: Flags::SPACE,
                        content: BoxContent::NewLine(space),
                        ..LayoutBox::default()
                    }
                } else {
                    LayoutBox::space(0.0)
                }
            }
            ParseNode::Verb {
                mode, body, star, ..
            } => build_verb(body, *star, *mode, options),
            ParseNode::HBox { body, .. } => partial(body, &options.with_font(None))?,
            ParseNode::HorizBrace {
                label,
                is_over,
                base,
                ..
            } => self.build_horiz_brace(label, *is_over, base, None, options)?,
            ParseNode::Enclose {
                label,
                background_color,
                border_color,
                body,
                ..
            } => {
                let color = |color: &Option<SmolStr>| color.as_deref().and_then(Color::parse);
                let colors = (background_color.is_some())
                    .then(|| (color(background_color), color(border_color)));
                self.build_enclose(label, colors, body, options)?
            }
            ParseNode::Lap {
                alignment, body, ..
            } => {
                // mathllap, mathrlap, mathclap
                let side = match alignment.as_str() {
                    "llap" => LapSide::Left,
                    "rlap" => LapSide::Right,
                    _ => LapSide::Center,
                };
                let inner = self.build_node(body, options)?;
                make_lap(side, true, inner, options)
            }
            ParseNode::MathChoice {
                display,
                text,
                script,
                scriptscript,
                ..
            } => {
                let body = [display, text, script, scriptscript][options.style.size()];
                partial(body, options)?
            }
            ParseNode::RaiseBox { dy, body, .. } => {
                let body = self.build_node(body, options)?;
                let dy = calculate_size(dy, options);
                make_vlist(VListPosition::Shift(-dy), vec![body.into()])
            }
            ParseNode::VCenter { body, .. } => {
                let body = self.build_node(body, options)?;
                let axis_height = options.metrics().axis_height;
                let dy = 0.5 * ((body.height - axis_height) - (body.depth + axis_height));
                make_vlist(VListPosition::Shift(dy), vec![body.into()])
            }
            ParseNode::XArrow {
                label, body, below, ..
            } => self.build_x_arrow(label, body.as_deref(), below.as_deref(), options)?,
            ParseNode::Pmb { mclass, body, .. } => {
                let class = MathClass::parse(mclass);
                let mut node = LayoutBox::span(class, real(body, options)?, Some(options));
                node.flags.insert(Flags::TEXT_SHADOW);
                node
            }
            ParseNode::HtmlMathMl { html, .. } => partial(html, options)?,
            ParseNode::CdLabel { side, label, .. } => {
                let new_options = options.with_style(options.style.superscript());
                let label = self
                    .build_sized_group(Some(label), &new_options, options)?
                    .wrap_fragment(options);
                // Zero out label height & depth, so vertical align of arrow is set
                // by the arrow height, not by the label.
                LayoutBox {
                    class: label.class,
                    flags: label.flags,
                    max_font_size: label.max_font_size,
                    content: BoxContent::CdLabel(Box::new(CdLabel {
                        is_left: side == "left",
                        bottom: 0.8 - label.depth,
                        label,
                    })),
                    ..LayoutBox::default()
                }
            }
            ParseNode::CdLabelParent { fragment, .. } => {
                // Wrap the vertical arrow and its labels.
                // The parent gets position: relative. The child gets position: absolute.
                // So CSS can locate the label correctly.
                let mut parent = self.build_node(fragment, options)?.wrap_fragment(options);
                if let BoxContent::Span(children) = parent.content {
                    parent.content = BoxContent::CdArrow(children);
                }
                parent
            }
            // The rest has no builder in KaTeX either.
            node => {
                return Err(ParseError::msg(format!(
                    "Got group of unknown type: '{}'",
                    node.type_name()
                )))
            }
        })
    }

    fn delimiters<'a>(
        &'a self,
        options: &'a LayoutOptions,
        mode: Mode,
        class: Option<MathClass>,
    ) -> Delimiters<'a> {
        Delimiters {
            options,
            mode,
            class,
        }
    }

    /// The body of a size or style command. Its parts stay parts of what is around it, so each of
    /// them gets the size.
    fn build_sizing(
        &self,
        value: &[ParseNode],
        options: &LayoutOptions,
        base_options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        let mut inner = self.build_expression(value, options, Surroundings::Partial)?;
        let multiplier = options.size_multiplier() / base_options.size_multiplier();
        // Add size-resetting classes to the inner list and set maxFontSize
        // manually. Handle nested size changes.
        for node in &mut inner {
            match &mut node.resize {
                None if options.size != base_options.size => {
                    node.resize = Some((base_options.size, options.size));
                }
                // This is a nested size change: e.g., inner[i] is the "b" in
                // `\Huge a \small b`. Override the old size (the `reset-` class)
                // but not the new size.
                Some((from, _)) if *from == options.size => *from = base_options.size,
                _ => {}
            }
            node.height *= multiplier;
            node.depth *= multiplier;
        }
        Ok(LayoutBox::fragment(inner))
    }

    // Superscript and subscripts are handled in the TeXbook on page
    // 445-446, rules 18(a-f).
    fn build_supsub(
        &self,
        value_base: Option<&ParseNode>,
        value_sup: Option<&ParseNode>,
        value_sub: Option<&ParseNode>,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        // Here is where we defer to the inner group if it should handle
        // superscripts and subscripts itself.
        let is_display = options.style.is_display();
        let scripts = Some((value_sup, value_sub));
        match value_base {
            // Operators handle supsubs differently when they have limits
            // (e.g. `\displaystyle\sum_2^3`)
            Some(
                group @ ParseNode::Op {
                    limits: true,
                    always_handle_sup_sub,
                    ..
                },
            ) if is_display || *always_handle_sup_sub == Some(true) => {
                return self.build_op(group, scripts, options);
            }
            Some(ParseNode::OperatorName {
                body,
                limits,
                always_handle_sup_sub: true,
                ..
            }) if is_display || *limits => {
                return self.build_operator_name(body, scripts, options);
            }
            Some(group @ ParseNode::Accent { base, .. }) if base.is_character_box() => {
                return self.build_accent(group, scripts, options);
            }
            Some(ParseNode::HorizBrace {
                label,
                is_over,
                base,
                ..
            }) if value_sub.is_none() == *is_over => {
                // Under a brace that has both, KaTeX shows the superscript.
                let script = match (value_sup, value_sub) {
                    (Some(sup), _) => Some((sup, options.style.superscript())),
                    (None, sub) => sub.map(|sub| (sub, options.style.subscript())),
                };
                return self.build_horiz_brace(label, *is_over, base, script, options);
            }
            _ => {}
        }

        let base = self.build_group(value_base, options)?;
        let metrics = options.metrics();

        // Rule 18a
        let mut sup_shift = 0.0;
        let mut sub_shift = 0.0;
        let is_char_box = value_base.is_some_and(ParseNode::is_character_box);
        let mut supm = None;
        if value_sup.is_some() {
            let new_options = options.with_style(options.style.superscript());
            supm = Some(self.build_sized_group(value_sup, &new_options, options)?);
            if !is_char_box {
                sup_shift = base.height
                    - new_options.metrics().sup_drop * new_options.size_multiplier()
                        / options.size_multiplier();
            }
        }
        let mut subm = None;
        if value_sub.is_some() {
            let new_options = options.with_style(options.style.subscript());
            subm = Some(self.build_sized_group(value_sub, &new_options, options)?);
            if !is_char_box {
                sub_shift = base.depth
                    + new_options.metrics().sub_drop * new_options.size_multiplier()
                        / options.size_multiplier();
            }
        }

        // Rule 18c
        let min_sup_shift = if options.style == MathStyle::Display {
            metrics.sup1
        } else if options.style.is_cramped() {
            metrics.sup3
        } else {
            metrics.sup2
        };

        // scriptspace is a font-size-independent size, so scale it
        // appropriately for use as the marginRight.
        let margin_right = 0.5 / metrics.pt_per_em / options.size_multiplier();
        // Subscripts shouldn't be shifted by the base's italic correction.
        // Account for that by shifting the subscript back the appropriate
        // amount. Note we only do this when the base is a single symbol.
        let is_oiint = matches!(
            value_base,
            Some(ParseNode::Op { name: Some(name), .. }) if name == "\\oiint" || name == "\\oiiint"
        );
        let margin_left = if base.symbol().is_some() || is_oiint {
            -base.italic
        } else {
            0.0
        };
        let supsub = match (supm, subm) {
            (Some(supm), Some(subm)) => {
                sup_shift = sup_shift
                    .max(min_sup_shift)
                    .max(supm.depth + 0.25 * metrics.x_height);
                sub_shift = sub_shift.max(metrics.sub2);

                let rule_width = metrics.default_rule_thickness;

                // Rule 18e
                let max_width = 4.0 * rule_width;
                if (sup_shift - supm.depth) - (subm.height - sub_shift) < max_width {
                    sub_shift = max_width - (sup_shift - supm.depth) + subm.height;
                    let psi = 0.8 * metrics.x_height - (sup_shift - supm.depth);
                    if psi > 0.0 {
                        sup_shift += psi;
                        sub_shift -= psi;
                    }
                }
                make_shifted_vlist(vec![
                    VListElem {
                        margin: [margin_left, margin_right],
                        ..VListElem::shifted(subm, sub_shift)
                    },
                    VListElem {
                        margin: [0.0, margin_right],
                        ..VListElem::shifted(supm, -sup_shift)
                    },
                ])
            }
            (None, Some(subm)) => {
                // Rule 18b
                sub_shift = sub_shift
                    .max(metrics.sub1)
                    .max(subm.height - 0.8 * metrics.x_height);
                let elem = VListElem {
                    margin: [margin_left, margin_right],
                    ..VListElem::new(subm)
                };
                make_vlist(VListPosition::Shift(sub_shift), vec![elem.into()])
            }
            (Some(supm), None) => {
                // Rule 18c, d
                sup_shift = sup_shift
                    .max(min_sup_shift)
                    .max(supm.depth + 0.25 * metrics.x_height);
                let elem = VListElem {
                    margin: [0.0, margin_right],
                    ..VListElem::new(supm)
                };
                make_vlist(VListPosition::Shift(-sup_shift), vec![elem.into()])
            }
            (None, None) => {
                return Err(ParseError::internal("supsub must have either sup or sub."))
            }
        };

        // Wrap the supsub vlist in a span.msupsub to reset text-align.
        let mclass = type_at_end(&base).unwrap_or(MathClass::Ord);
        let supsub = LayoutBox::span(None, vec![supsub], None).with_align(Align::Left);
        Ok(LayoutBox::span(
            Some(mclass),
            vec![base, supsub],
            Some(options),
        ))
    }

    /// Fractions are handled in the TeXbook on pages 444-445, rules 15(a-e).
    fn build_genfrac(&self, group: &ParseNode, options: &LayoutOptions) -> ParseResult<LayoutBox> {
        let ParseNode::GenFrac {
            mode,
            continued,
            numer,
            denom,
            has_bar_line,
            left_delim,
            right_delim,
            bar_size,
            ..
        } = group
        else {
            unreachable!("a genfrac");
        };
        let style = options.style;
        let metrics = options.metrics();

        let numer_options = options.with_style(style.numerator());
        let mut numerm = self.build_sized_group(Some(numer), &numer_options, options)?;
        if *continued {
            // \cfrac inserts a \strut into the numerator.
            // Get \strut dimensions from TeXbook page 353.
            numerm.height = numerm.height.max(8.5 / metrics.pt_per_em);
            numerm.depth = numerm.depth.max(3.5 / metrics.pt_per_em);
        }
        let denom_options = options.with_style(style.denominator());
        let denomm = self.build_sized_group(Some(denom), &denom_options, options)?;

        let default_rule = metrics.default_rule_thickness;
        let rule_width = match (has_bar_line, bar_size) {
            (false, _) => 0.0,
            (true, None) => default_rule,
            (true, Some(size)) => {
                let size = calculate_size(size, options);
                // A bar of no size gets the default one.
                if size == 0.0 {
                    default_rule
                } else {
                    size.max(0.0)
                }
            }
        };
        let rule_spacing = if *has_bar_line {
            rule_width
        } else {
            default_rule
        };

        // Rule 15b
        let (mut num_shift, clearance, mut denom_shift) = if style.is_display() {
            let clearance = if rule_width > 0.0 {
                3.0 * rule_spacing
            } else {
                7.0 * rule_spacing
            };
            (metrics.num1, clearance, metrics.denom1)
        } else if rule_width > 0.0 {
            (metrics.num2, rule_spacing, metrics.denom2)
        } else {
            (metrics.num3, 3.0 * rule_spacing, metrics.denom2)
        };

        let mut frac = if !has_bar_line {
            // Rule 15c
            let candidate_clearance = (num_shift - numerm.depth) - (denomm.height - denom_shift);
            if candidate_clearance < clearance {
                num_shift += 0.5 * (clearance - candidate_clearance);
                denom_shift += 0.5 * (clearance - candidate_clearance);
            }
            make_shifted_vlist(vec![
                VListElem::shifted(denomm, denom_shift),
                VListElem::shifted(numerm, -num_shift),
            ])
        } else {
            // Rule 15d
            let axis_height = metrics.axis_height;
            let above = (num_shift - numerm.depth) - (axis_height + 0.5 * rule_width);
            if above < clearance {
                num_shift += clearance - above;
            }
            let below = (axis_height - 0.5 * rule_width) - (denomm.height - denom_shift);
            if below < clearance {
                denom_shift += clearance - below;
            }
            let mid_shift = -(axis_height - 0.5 * rule_width);
            make_shifted_vlist(vec![
                VListElem::shifted(denomm, denom_shift),
                VListElem::shifted(self.make_line(rule_width, false, options), mid_shift),
                VListElem::shifted(numerm, -num_shift),
            ])
        };

        // Since we manually change the style sometimes (with \dfrac or \tfrac),
        // account for the possible size change here.
        // Rule 15e
        let delim_size = if style.is_display() {
            metrics.delim1
        } else if style.size() == 3 {
            options.with_style(MathStyle::Script).metrics().delim2
        } else {
            metrics.delim2
        };
        let delimiter = |delim: &Option<SmolStr>, class: MathClass| match delim {
            None => make_null_delimiter(options, Some(class)),
            Some(delim) => self
                .delimiters(options, *mode, Some(class))
                .custom_sized(delim, delim_size, true),
        };
        let left = delimiter(left_delim, MathClass::Open);
        let right = if *continued {
            LayoutBox::span(None, Vec::new(), None) // zero width for \cfrac
        } else {
            delimiter(right_delim, MathClass::Close)
        };
        frac = LayoutBox::span(None, vec![frac], None).with_align(Align::Center);
        Ok(LayoutBox::span(
            Some(MathClass::Ord),
            vec![left, frac, right],
            Some(options),
        ))
    }

    /// Square roots are handled in the TeXbook pg. 443, Rule 11.
    fn build_sqrt(
        &self,
        body: &ParseNode,
        index: Option<&ParseNode>,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        let metrics = options.metrics();
        // First, we do the same steps as in overline to build the inner group
        // and line
        let mut inner = self.build_node(body, &options.with_cramped_style())?;
        if inner.height == 0.0 {
            // Render a small surd.
            inner.height = metrics.x_height;
        }
        // Some groups can return document fragments.  Handle those by wrapping
        // them in a span.
        let mut inner = inner.wrap_fragment(options);

        // Calculate the minimum size for the \surd delimiter
        let theta = metrics.default_rule_thickness;
        let phi = if options.style.is_display() {
            metrics.x_height
        } else {
            theta
        };
        // Calculate the clearance between the body and line
        let mut line_clearance = theta + phi / 4.0;
        let min_delimiter_height = inner.height + inner.depth + line_clearance + theta;

        // Create a sqrt SVG of the required minimum size
        let root = make_root_image(min_delimiter_height, options);
        let image_height = root.image.height;
        let delim_depth = image_height - root.rule_width;

        // Adjust the clearance based on the delimiter size
        if delim_depth > inner.height + inner.depth + line_clearance {
            line_clearance = (line_clearance + delim_depth - inner.height - inner.depth) / 2.0;
        }

        // Shift the sqrt image
        let image_shift = image_height - inner.height - line_clearance - root.rule_width;
        inner.padding[0] = written(root.advance_width);

        // Overlay the image and the argument.
        let kern = -(inner.height + image_shift);
        let body = make_vlist(
            VListPosition::FirstBaseline,
            vec![
                VListElem::left(inner).into(),
                VListItem::Kern(kern),
                root.image.into(),
                VListItem::Kern(root.rule_width),
            ],
        );
        let mut children = Vec::with_capacity(2);
        if let Some(index) = index {
            // Handle the optional root index
            // The index is always in scriptscript style
            let new_options = options.with_style(MathStyle::ScriptScript);
            let rootm = self.build_sized_group(Some(index), &new_options, options)?;
            // The amount the index is shifted by. This is taken from the TeX
            // source, in the definition of `\r@@t`.
            let to_shift = 0.6 * (body.height - body.depth);
            // Build a VList with the superscript shifted up correctly
            let list = make_vlist(VListPosition::Shift(-to_shift), vec![rootm.into()]);
            // Add a class surrounding it so we can add on the appropriate kerning
            let mut wrap = LayoutBox::span(None, vec![list], None);
            wrap.padding = [0.277_777_777_8, -0.555_555_555_6];
            children.push(wrap);
        }
        children.push(body);
        Ok(LayoutBox::span(
            Some(MathClass::Ord),
            children,
            Some(options),
        ))
    }

    // NOTE: Unlike most `htmlBuilder`s, this one handles not only "accent", but
    // also "supsub" since an accent can affect super/subscripting.
    fn build_accent(
        &self,
        group: &ParseNode,
        scripts: Option<(Option<&ParseNode>, Option<&ParseNode>)>,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        let ParseNode::Accent {
            mode,
            label,
            is_stretchy,
            is_shifty,
            base,
            ..
        } = group
        else {
            unreachable!("an accent");
        };
        // If our base is a character box, and we have superscripts and
        // subscripts, the supsub will defer to us. In particular, we want
        // to attach the superscripts and subscripts to the inner body (so
        // that the position of the super/subscripts won't be affected by
        // the height of the accent). We accomplish this by sticking the
        // base of the accent into the base of the supsub, and rendering
        // that, while keeping track of where the accent is.
        let supsub = scripts
            .map(|(sup, sub)| self.build_supsub(Some(base), sup, sub, options))
            .transpose()?;

        // Build the base group
        let body = self.build_node(base, &options.with_cramped_style())?;
        // Does the accent need to shift for the skew of a character?
        let must_shift = *is_shifty == Some(true) && base.is_character_box();
        // Calculate the skew of the accent. This is based on the line "If the
        // nucleus is not a single character, let s = 0; otherwise set s to the
        // kern amount for the nucleus followed by the \skewchar of its font."
        // Note that our skew metrics are just the kern between each character
        // and the skewchar.
        let skew = if must_shift {
            base_symbol(&body).map_or(0.0, |symbol| symbol.skew)
        } else {
            0.0
        };
        let accent_below = label == "\\c";

        let list = if *is_stretchy == Some(true) {
            let accent = stretchy_svg(label, num_chars(base), options);
            let elem = VListElem {
                // The accent is that much narrower, and to the right.
                margin: [if skew > 0.0 { 2.0 * skew } else { 0.0 }, 0.0],
                ..VListElem::left(accent)
            };
            make_vlist(VListPosition::FirstBaseline, vec![body.into(), elem.into()])
        } else {
            // calculate the amount of space between the body and the accent
            let mut clearance = if accent_below {
                body.height + body.depth
            } else {
                body.height.min(options.metrics().x_height)
            };
            // Build the accent
            let (accent, width) = if label == "\\vec" {
                // Before version 0.9, \vec used the combining font glyph U+20D7.
                // But browsers, especially Safari, are not consistent in how they
                // render combining characters when not preceded by a character.
                // So now we use an SVG.
                // If Safari reforms, we should consider reverting to the glyph.
                (static_svg("vec", options), static_svg_size("vec").0)
            } else {
                let mut accent = make_ord(label, *mode, options, OrdKind::TextOrd)?;
                // Remove the italic correction of the accent, because it only serves to
                // shift the accent over to a place we don't want.
                accent.italic = 0.0;
                if accent_below {
                    clearance += accent.depth;
                }
                let width = accent.symbol().map_or(0.0, |symbol| symbol.width);
                (accent, width)
            };
            let mut accent = LayoutBox::span(None, vec![accent], None);
            accent.flags.insert(Flags::POSITIONED);
            // "Full" accents expand the width of the resulting symbol to be
            // at least the width of the accent, and overlap directly onto the
            // character without any vertical offset.
            if label == "\\textcircled" {
                clearance = body.height;
                // \textcircled uses the \bigcirc glyph, so it needs some
                // vertical adjustment to match LaTeX.
                accent.offset = [skew, 0.2];
            } else {
                // Shift the accent over by the skew. Note that the accent has zero
                // width, so half of its width is taken off here.
                accent.offset = [skew - width / 2.0, 0.0];
                accent.flags.insert(Flags::NO_WIDTH);
            }
            make_vlist(
                VListPosition::FirstBaseline,
                vec![body.into(), VListItem::Kern(-clearance), accent.into()],
            )
        };
        let accent_wrap = LayoutBox::span(Some(MathClass::Ord), vec![list], Some(options))
            .with_align(Align::Center);

        let Some(mut supsub) = supsub else {
            return Ok(accent_wrap);
        };
        // Here, we replace the "base" child of the supsub with our newly
        // generated accent.
        // Since we don't rerun the height calculation after replacing the
        // accent, we manually recalculate height.
        supsub.height = accent_wrap.height.max(supsub.height);
        // Accents should always be ords, even when their innards are not.
        supsub.class = Some(MathClass::Ord);
        if let BoxContent::Span(children) = &mut supsub.content {
            children[0] = accent_wrap;
        }
        Ok(supsub)
    }

    fn build_accent_under(
        &self,
        label: &str,
        base: &ParseNode,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        // Treat under accents much like underlines.
        let inner = self.build_node(base, options)?;
        let accent = stretchy_svg(label, num_chars(base), options);
        let kern = if label == "\\utilde" { 0.12 } else { 0.0 };
        // Generate the vlist, with the appropriate kerns
        let list = make_vlist(
            VListPosition::Top(inner.height),
            vec![
                VListElem::left(accent).into(),
                VListItem::Kern(kern),
                inner.into(),
            ],
        );
        Ok(LayoutBox::span(
            Some(MathClass::Ord),
            vec![list],
            Some(options),
        ))
    }

    // NOTE: Unlike most `htmlBuilder`s, this one handles not only "op", but also
    // "supsub" since some of them (like \int) can affect super/subscripting.
    fn build_op(
        &self,
        group: &ParseNode,
        scripts: Option<(Option<&ParseNode>, Option<&ParseNode>)>,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        let ParseNode::Op {
            mode,
            suppress_base_shift,
            symbol,
            name,
            body,
            ..
        } = group
        else {
            unreachable!("an op");
        };
        let name = name.as_deref().unwrap_or_default();
        // Most symbol operators get larger in displaystyle (rule 13)
        let is_large = options.style.is_display() && *symbol && name != "\\smallint";
        // The glyph and the oval across it, which has no font.
        let (glyph, oval) = match name {
            "\\oiint" => ("\\iint", Some(["oiintSize1", "oiintSize2"])),
            "\\oiiint" => ("\\iiint", Some(["oiiintSize1", "oiiintSize2"])),
            name => (name, None),
        };
        let is_oval = oval.is_some();
        let mut base = if *symbol {
            // If this is a symbol, create the symbol.
            let (font, class) = if is_large {
                (FontId::Size2Regular, LARGE_OP)
            } else {
                (FontId::Size1Regular, SMALL_OP)
            };
            let mut base = make_symbol(
                glyph,
                font,
                font,
                Mode::Math,
                Some(options),
                Some(MathClass::Op),
                class,
            );
            base.flags.insert(Flags::POSITIONED);
            match oval {
                None => base,
                Some(oval) => {
                    // We're in \oiint or \oiiint. Overlay the oval.
                    let italic = base.italic;
                    let oval = static_svg(oval[usize::from(is_large)], options);
                    let shift = if is_large { 0.08 } else { 0.0 };
                    let mut list = make_shifted_vlist(vec![
                        VListElem::new(base),
                        VListElem::shifted(oval, shift),
                    ]);
                    list.class = Some(MathClass::Op);
                    list.italic = italic;
                    list
                }
            }
        } else if let Some(body) = body {
            // If this is a list, compose that list.
            let mut inner = self.build_expression(body, options, Surroundings::REAL)?;
            if inner.len() == 1 && inner[0].symbol().is_some() {
                let mut base = inner.remove(0);
                base.class = Some(MathClass::Op); // replace old mclass
                base
            } else {
                LayoutBox::span(Some(MathClass::Op), inner, Some(options))
            }
        } else {
            // Otherwise, this is a text operator. Build the text from the
            // operator's name.
            let letters = name.char_indices().skip(1).map(|(index, letter)| {
                let letter = &name[index..index + letter.len_utf8()];
                mathsym(letter, *mode, options, None)
            });
            let mut letters = letters.collect();
            join_text(&mut letters);
            LayoutBox::span(Some(MathClass::Op), letters, Some(options))
        };

        // If content of op is a single symbol, shift it vertically.
        let mut base_shift = 0.0;
        let mut slant = 0.0;
        if (base.symbol().is_some() || is_oval) && *suppress_base_shift != Some(true) {
            // We suppress the shift of the base of \overset and \underset. Otherwise,
            // shift the symbol so its center lies on the axis (rule 13). It
            // appears that our fonts have the centers of the symbols already
            // almost on the axis, so these numbers are very small. Note we
            // don't actually apply this here, but instead it is used either in
            // the vlist creation or separately when there are no limits.
            base_shift = (base.height - base.depth) / 2.0 - options.metrics().axis_height;
            // The slant of the symbol is just its italic correction.
            slant = base.italic;
        }
        match scripts {
            Some((sup, sub)) => self.assemble_supsub(base, sup, sub, options, slant, base_shift),
            None => {
                base.offset[1] = base_shift;
                Ok(base)
            }
        }
    }

    // NOTE: Unlike most `htmlBuilder`s, this one handles not only
    // "operatorname", but also  "supsub" since \operatorname* can
    // affect super/subscripting.
    fn build_operator_name(
        &self,
        body: &[ParseNode],
        scripts: Option<(Option<&ParseNode>, Option<&ParseNode>)>,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        let body: Vec<ParseNode> = body
            .iter()
            .map(|child| match child.symbol_text() {
                Some(text) => ParseNode::TextOrd {
                    mode: child.mode(),
                    text: SmolStr::new(text),
                    loc: None,
                },
                None => child.clone(),
            })
            .collect();
        // Consolidate function names into symbol characters.
        let mut expression = self.build_expression(
            &body,
            &options.with_font(Some(MathFont::MathRm)),
            Surroundings::REAL,
        )?;
        for child in &mut expression {
            if let BoxContent::Symbol(symbol) = &mut child.content {
                // Per amsopn package,
                // change minus to hyphen and \ast to asterisk
                if symbol.text.contains(['\u{2212}', '\u{2217}']) {
                    let text = symbol
                        .text
                        .replacen('\u{2212}', "-", 1)
                        .replacen('\u{2217}', "*", 1);
                    symbol.text = text.into();
                }
            }
        }
        let base = LayoutBox::span(Some(MathClass::Op), expression, Some(options));
        match scripts {
            Some((sup, sub)) => self.assemble_supsub(base, sup, sub, options, 0.0, 0.0),
            None => Ok(base),
        }
    }

    // For an operator with limits, assemble the base, sup, and sub into a span.
    fn assemble_supsub(
        &self,
        base: LayoutBox,
        sup_group: Option<&ParseNode>,
        sub_group: Option<&ParseNode>,
        options: &LayoutOptions,
        slant: f64,
        base_shift: f64,
    ) -> ParseResult<LayoutBox> {
        let metrics = options.metrics();
        let base = LayoutBox::span(None, vec![base], None);
        let sub_is_single_character = sub_group.is_some_and(ParseNode::is_character_box);
        // We manually have to handle the superscripts and subscripts. This,
        // aside from the kern calculations, is copied from supsub.
        let script = |group: Option<&ParseNode>, style: MathStyle| {
            group
                .map(|group| {
                    self.build_sized_group(Some(group), &options.with_style(style), options)
                })
                .transpose()
        };
        let sup = script(sup_group, options.style.superscript())?.map(|elem| {
            let kern = metrics
                .big_op_spacing1
                .max(metrics.big_op_spacing3 - elem.depth);
            let elem = VListElem {
                margin: [slant, 0.0],
                ..VListElem::new(elem)
            };
            (kern, elem)
        });
        let sub = script(sub_group, options.style.subscript())?.map(|elem| {
            let kern = metrics
                .big_op_spacing2
                .max(metrics.big_op_spacing4 - elem.height);
            let elem = VListElem {
                margin: [-slant, 0.0],
                ..VListElem::new(elem)
            };
            (kern, elem)
        });
        let has_sub = sub.is_some();

        // Build the final group as a vlist of the possible subscript, base,
        // and possible superscript.
        let pad = VListItem::Kern;
        let spacing = metrics.big_op_spacing5;
        let list = match (sup, sub) {
            (Some((sup_kern, sup)), Some((sub_kern, sub))) => {
                let bottom =
                    spacing + sub.elem.height + sub.elem.depth + sub_kern + base.depth + base_shift;
                make_vlist(
                    VListPosition::Bottom(bottom),
                    vec![
                        pad(spacing),
                        sub.into(),
                        pad(sub_kern),
                        base.into(),
                        pad(sup_kern),
                        sup.into(),
                        pad(spacing),
                    ],
                )
            }
            (None, Some((sub_kern, sub))) => {
                let top = base.height - base_shift;
                // Shift the limits by the slant of the symbol. Note
                // that we are supposed to shift the limits by 1/2 of the slant,
                // but since we are centering the limits adding a full slant of
                // margin will shift by 1/2 that.
                make_vlist(
                    VListPosition::Top(top),
                    vec![pad(spacing), sub.into(), pad(sub_kern), base.into()],
                )
            }
            (Some((sup_kern, sup)), None) => {
                let bottom = base.depth + base_shift;
                make_vlist(
                    VListPosition::Bottom(bottom),
                    vec![base.into(), pad(sup_kern), sup.into(), pad(spacing)],
                )
            }
            // This case probably shouldn't occur (this would mean the
            // supsub was sending us a group with no superscript or
            // subscript) but be safe.
            (None, None) => return Ok(base),
        };

        let mut parts = Vec::with_capacity(2);
        if has_sub && slant != 0.0 && !sub_is_single_character {
            // A negative margin-left was applied to the lower limit.
            // Avoid an overlap by placing a spacer on the left on the group.
            parts.push(make_glue(slant, options));
        }
        parts.push(list);
        let limits = LayoutBox::span(Some(MathClass::Op), parts, Some(options));
        Ok(limits.with_align(Align::Center))
    }

    fn build_left_right(
        &self,
        group: &ParseNode,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        let ParseNode::LeftRight {
            mode,
            body,
            left,
            right,
            right_color,
            ..
        } = group
        else {
            unreachable!("a leftright");
        };
        // Build the inner expression
        let surroundings = Surroundings::Real {
            before: Some(MathClass::Open),
            after: Some(MathClass::Close),
        };
        let mut inner = self.build_expression(body, options, surroundings)?;
        // Calculate its height and depth
        let (mut height, mut depth) = (0.0_f64, 0.0_f64);
        for node in inner.iter().filter(|node| node.middle.is_none()) {
            height = height.max(node.height);
            depth = depth.max(node.depth);
        }
        // The size of delimiters is the same, regardless of what style we are
        // in. Thus, to correctly calculate the size of delimiter we need around
        // a group, we scale down the inner size based on the size.
        height *= options.size_multiplier();
        depth *= options.size_multiplier();

        let delimiter = |delim: &str, options: &LayoutOptions, class: Option<MathClass>| {
            if delim == "." {
                // Empty delimiters in \left and \right make null delimiter spaces.
                make_null_delimiter(options, class)
            } else {
                // Otherwise, use leftRightDelim to generate the correct sized
                // delimiter.
                self.delimiters(options, *mode, class)
                    .left_right(delim, height, depth)
            }
        };
        // Handle middle delimiters
        for node in &mut inner {
            if let Some(middle) = node.middle.take() {
                // Apply the options that were active when \middle was called
                let (delim, options) = *middle;
                *node = delimiter(&delim, &options, None);
            }
        }
        // Add it to the beginning of the expression
        inner.insert(0, delimiter(left, options, Some(MathClass::Open)));
        // Same for the right delimiter, but using color specified by \color
        let right_options = match right_color {
            Some(color) => options.with_color(Color::parse(color)),
            None => *options,
        };
        // Add it to the end of the expression.
        inner.push(delimiter(right, &right_options, Some(MathClass::Close)));
        Ok(LayoutBox::span(
            Some(MathClass::Inner),
            inner,
            Some(options),
        ))
    }

    // smash, with optional [tb], as in AMS
    fn build_smash(
        &self,
        body: &ParseNode,
        smash_height: bool,
        smash_depth: bool,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        let mut inner = self.build_node(body, options)?;
        if smash_height && smash_depth {
            let mut node = LayoutBox::span(None, vec![inner], None);
            (node.height, node.depth) = (0.0, 0.0);
            let mut smash = LayoutBox::span(Some(MathClass::Ord), vec![node], Some(options));
            smash.flags.insert(Flags::NO_LINE_HEIGHT);
            return Ok(smash);
        }
        if smash_height {
            inner.height = 0.0;
        }
        if smash_depth {
            inner.depth = 0.0;
        }
        let node = LayoutBox::span(None, vec![inner], None);
        if !smash_height && !smash_depth {
            return Ok(node);
        }
        // At this point, we've reset the TeX-like height and depth values.
        // But the span still has an HTML line height.
        // makeVList applies "display: table-cell", which prevents the browser
        // from acting on that line height. So we'll call makeVList now.
        let list = make_vlist(VListPosition::FirstBaseline, vec![node.into()]);
        // For spacing, TeX treats \hphantom as a math group (same spacing as ord).
        Ok(LayoutBox::span(
            Some(MathClass::Ord),
            vec![list],
            Some(options),
        ))
    }

    // NOTE: Unlike most `htmlBuilder`s, this one handles not only "horizBrace", but
    // also "supsub" since an over/underbrace can affect super/subscripting.
    fn build_horiz_brace(
        &self,
        label: &str,
        is_over: bool,
        base: &ParseNode,
        script: Option<(&ParseNode, MathStyle)>,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        // Ref: LaTeX source2e: }}}\limits}
        // i.e. LaTeX treats the brace similar to an op and passes it
        // with \limits, so we need to assign supsub style.
        let script = script
            .map(|(script, style)| {
                self.build_sized_group(Some(script), &options.with_style(style), options)
            })
            .transpose()?;

        // Build the base group
        let body = self.build_node(base, &options.with_base_style(MathStyle::Display))?;
        // Create the stretchy element
        let brace = stretchy_svg(label, 0, options);

        // Generate the vlist, with the appropriate kerns        ┏━━━━━━━━┓
        // This first vlist contains the content and the brace:   equation
        let mut list = if is_over {
            make_vlist(
                VListPosition::FirstBaseline,
                vec![
                    body.into(),
                    VListItem::Kern(0.1),
                    VListElem::left(brace).into(),
                ],
            )
        } else {
            make_vlist(
                VListPosition::Bottom(body.depth + 0.1 + brace.height),
                vec![
                    VListElem::left(brace).into(),
                    VListItem::Kern(0.1),
                    body.into(),
                ],
            )
        };
        let span = |list: LayoutBox| {
            LayoutBox::span(Some(MathClass::Inner), vec![list], Some(options))
                .with_align(Align::Center)
        };
        if let Some(script) = script {
            // To write the supsub, wrap the first vlist in another vlist:
            // They can't all go in the same vlist, because the note might be
            // wider than the equation. We want the equation to control the
            // brace width.

            //      note          long note           long note
            //   ┏━━━━━━━━┓   or    ┏━━━┓     not    ┏━━━━━━━━━┓
            //    equation           eqn                 eqn
            let inner = span(list);
            list = if is_over {
                make_vlist(
                    VListPosition::FirstBaseline,
                    vec![inner.into(), VListItem::Kern(0.2), script.into()],
                )
            } else {
                make_vlist(
                    VListPosition::Bottom(inner.depth + 0.2 + script.height + script.depth),
                    vec![script.into(), VListItem::Kern(0.2), inner.into()],
                )
            };
        }
        Ok(span(list))
    }

    /// `\colorbox`, `\fbox`, `\cancel` and others. Those with a background color have two colors.
    fn build_enclose(
        &self,
        label: &str,
        colors: Option<(Option<Color>, Option<Color>)>,
        body: &ParseNode,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        // \cancel, \bcancel, \xcancel, \sout, \fbox, \colorbox, \fcolorbox, \phase
        // Some groups can return document fragments.  Handle those by wrapping
        // them in a span.
        let mut inner = self.build_node(body, options)?.wrap_fragment(options);
        let metrics = options.metrics();
        // In the LaTeX cancel package, line geometry is slightly different
        // depending on whether the subject is wider than it is tall, or vice versa.
        // We don't know the width of a group, so as a proxy, we test if
        // the subject is a single character. This captures most of the
        // subjects that should get the "tall" treatment.
        let is_single_char = body.is_character_box();
        let is_cancel = matches!(label, "\\cancel" | "\\bcancel" | "\\xcancel");

        let graphic = |graphic: Graphic, height: f64| LayoutBox {
            height,
            ..LayoutBox::leaf(BoxContent::Graphic(Box::new(graphic)), options)
        };
        let (image, image_shift) = match label {
            "\\sout" => {
                let line = Graphic::Line {
                    thickness: 0.08,
                    is_dashed: false,
                };
                let height = metrics.default_rule_thickness / options.size_multiplier();
                let mut image = graphic(line, height);
                image.color = None;
                (image, -0.5 * metrics.x_height)
            }
            "\\phase" => {
                // Set a couple of dimensions from the steinmetz package.
                let size = |number: f64, unit: &'static str| {
                    let unit = SmolStr::new_static(unit);
                    calculate_size(&Measurement { number, unit }, options)
                };
                let line_weight = size(0.6, "pt");
                let clearance = size(0.35, "ex");
                // Prevent size changes like \Huge from affecting line thickness
                let new_options = options.with_base_sizing();
                let scale = options.size_multiplier() / new_options.size_multiplier();
                let angle_height = inner.height + inner.depth + line_weight + clearance;
                // Reserve a left pad for the angle.
                inner.padding[0] = written(angle_height / 2.0 + line_weight);
                // Create an SVG
                let view_box_height = (1000.0 * angle_height * scale).floor() as i64;
                let path = phase_path(view_box_height);
                let mut image = hide_tail_svg(path, 0.0, angle_height, view_box_height, options);
                (image.height, image.depth) = (0.0, 0.0);
                (image, inner.depth + line_weight + clearance)
            }
            _ if is_cancel => {
                // Add horizontal padding
                if !is_single_char {
                    inner.padding = [0.2; 2];
                }
                // Add vertical padding
                let pad = if is_single_char { 0.2 } else { 0.0 };
                let height = inner.height + inner.depth + 2.0 * pad;
                let strokes = Graphic::Strokes {
                    height,
                    rises: label != "\\bcancel",
                    falls: label != "\\cancel",
                };
                (graphic(strokes, height), inner.depth + pad)
            }
            "\\angl" => {
                inner.padding = [0.03889; 2];
                let line = metrics.default_rule_thickness;
                let bottom_pad = (0.25 - inner.depth).max(0.0);
                let height = inner.height + inner.depth + 4.0 * line + bottom_pad;
                let frame = Graphic::Frame {
                    height,
                    background: None,
                    border: line,
                    border_color: None,
                    is_angle: true,
                };
                (graphic(frame, height), inner.depth + bottom_pad)
            }
            _ => {
                inner.padding = [0.3; 2];
                let has_border = label != "\\colorbox";
                let border = if has_border { metrics.fboxrule } else { 0.0 };
                let pad = metrics.fboxsep + border;
                let height = inner.height + inner.depth + 2.0 * pad;
                let (background, border_color) = colors.unwrap_or_default();
                let frame = Graphic::Frame {
                    height,
                    background,
                    border,
                    border_color,
                    is_angle: false,
                };
                (graphic(frame, height), inner.depth + pad)
            }
        };

        let (height, depth) = (inner.height, inner.depth);
        let image = VListElem {
            is_left: is_cancel || label == "\\phase",
            ..VListElem::shifted(image, image_shift)
        };
        let inner = VListElem::new(inner);
        let mut list = make_shifted_vlist(if colors.is_some() {
            // Put the color background behind inner;
            vec![image, inner]
        } else {
            // Write the \cancel stroke on top of inner.
            vec![inner, image]
        });
        if is_cancel {
            // The cancel package documentation says that cancel lines add their height
            // to the expression, but tests show that isn't how it actually works.
            (list.height, list.depth) = (height, depth);
        }
        let mut node = LayoutBox::span(Some(MathClass::Ord), vec![list], Some(options));
        if is_cancel && !is_single_char {
            // cancel does not create horiz space for its line extension.
            node.margin = [-0.2; 2];
        }
        Ok(node)
    }

    fn build_x_arrow(
        &self,
        label: &str,
        body: Option<&ParseNode>,
        below: Option<&ParseNode>,
        options: &LayoutOptions,
    ) -> ParseResult<LayoutBox> {
        let style = options.style;
        let padding = if label.starts_with("\\x") {
            [0.5, 0.5]
        } else {
            [0.27778, 0.55556]
        };
        // Build the argument groups in the appropriate style.
        // Ref: amsmath.dtx:   \hbox{$\scriptstyle\mkern#3mu{#6}\mkern#4mu$}%
        let padded = |group: Option<&ParseNode>, style: MathStyle| {
            // Some groups can return document fragments.  Handle those by wrapping
            // them in a span.
            let mut group = self
                .build_sized_group(group, &options.with_style(style), options)?
                .wrap_fragment(options);
            group.padding = padding;
            ParseResult::Ok(group)
        };
        let upper = padded(body, style.superscript())?;
        let lower = match below {
            // Build the lower group
            Some(below) => Some(padded(Some(below), style.subscript())?),
            None => None,
        };
        let arrow = stretchy_svg(label, 0, options);

        // Re shift: Note that stretchySvg returned arrowBody.depth = 0.
        // The point we want on the math axis is at 0.5 * arrowBody.height.
        let axis_height = options.metrics().axis_height;
        let half = 0.5 * arrow.height;
        let arrow_shift = -axis_height + half;
        // 2 mu kern. Ref: amsmath.dtx: #7\if0#2\else\mkern#2mu\fi
        let mut upper_shift = -axis_height - half - 0.111; // 0.111 em = 2 mu
        if upper.depth > 0.25 || label == "\\xleftequilibrium" {
            upper_shift -= upper.depth; // shift up if depth encroaches
        }

        // Generate the vlist
        let mut elems = vec![
            VListElem::shifted(upper, upper_shift),
            VListElem {
                shift: arrow_shift,
                ..VListElem::left(arrow)
            },
        ];
        if let Some(lower) = lower {
            let lower_shift = -axis_height + lower.height + half + 0.111;
            elems.push(VListElem::shifted(lower, lower_shift));
        }
        let list = make_shifted_vlist(elems);
        Ok(
            LayoutBox::span(Some(MathClass::Rel), vec![list], Some(options))
                .with_align(Align::Center),
        )
    }

    fn build_array(&self, group: &ParseNode, options: &LayoutOptions) -> ParseResult<LayoutBox> {
        let ParseNode::Array {
            body,
            row_gaps,
            hlines_before_row,
            cols,
            col_separation_type,
            hskip_before_and_after,
            add_jot,
            arraystretch,
            tags,
            ..
        } = group
        else {
            unreachable!("an array");
        };
        let metrics = options.metrics();
        // Horizontal spacing
        let rule_thickness = metrics.array_rule_width;
        let pt = 1.0 / metrics.pt_per_em;
        let separation = col_separation_type.as_deref();
        let array_col_sep = if separation == Some("small") {
            // We're in a {smallmatrix}. Default column space is \thickspace,
            // i.e. 5/18em = 0.2778em, per amsmath.dtx for {smallmatrix}.
            // But that needs adjustment because LaTeX applies \scriptstyle to the
            // entire array, including the colspace, but this function applies
            // \scriptstyle only inside each element.
            let local = options.with_style(MathStyle::Script).size_multiplier();
            0.2778 * (local / options.size_multiplier())
        } else {
            5.0 * pt // default value, i.e. \arraycolsep in article.cls
        };

        // Vertical spacing
        let baselineskip = if separation == Some("CD") {
            let unit = SmolStr::new_static("ex");
            calculate_size(&Measurement { number: 3.0, unit }, options)
        } else {
            12.0 * pt // see size10.clo
        };
        // Default \jot from ltmath.dtx
        // TODO(edemaine): allow overriding \jot via \setlength (#687)
        let jot = 3.0 * pt;
        let arrayskip = arraystretch * baselineskip;
        let arstrut_height = 0.7 * arrayskip; // \strutbox in ltfsstrc.dtx and
        let arstrut_depth = 0.3 * arrayskip; // \@arstrutbox in lttab.dtx

        let mut total_height = 0.0;

        // Set a position for \hline(s) at the top of the array, if any.
        let mut hlines: Vec<(f64, bool)> = Vec::new();
        let mut set_hline_pos = |lines: &[bool], total_height: &mut f64| {
            for (index, &is_dashed) in lines.iter().enumerate() {
                if index > 0 {
                    *total_height += 0.25;
                }
                hlines.push((*total_height, is_dashed));
            }
        };
        set_hline_pos(&hlines_before_row[0], &mut total_height);

        let mut rows = Vec::with_capacity(body.len());
        let nc = body.iter().map(Vec::len).max().unwrap_or(0);
        for (r, inrow) in body.iter().enumerate() {
            let mut height = arstrut_height; // \@array adds an \@arstrut
            let mut depth = arstrut_depth; // to each tow (via the template)
            let mut cells = Vec::with_capacity(inrow.len());
            for cell in inrow {
                let elt = self.build_node(cell, options)?;
                depth = depth.max(elt.depth);
                height = height.max(elt.height);
                cells.push(Some(elt));
            }

            let mut gap = 0.0;
            if let Some(Some(row_gap)) = row_gaps.get(r) {
                gap = calculate_size(row_gap, options);
                if gap > 0.0 {
                    // \@argarraycr
                    gap += arstrut_depth;
                    depth = depth.max(gap); // \@xargarraycr
                    gap = 0.0;
                }
            }
            // In AMS multiline environments such as aligned and gathered, rows
            // correspond to lines that have additional \jot added to the
            // \baselineskip via \openup.
            // We simulate this by adding \jot depth to each row except the last.
            if *add_jot == Some(true) && r < body.len() - 1 {
                depth += jot;
            }

            total_height += height;
            let pos = total_height;
            total_height += depth + gap; // \@yargarraycr
            rows.push(Row {
                cells,
                height,
                depth,
                pos,
            });

            // Set a position for \hline(s), if any.
            set_hline_pos(&hlines_before_row[r + 1], &mut total_height);
        }

        let offset = total_height / 2.0 + metrics.axis_height;
        let col_descriptions = cols.as_deref().unwrap_or_default();

        let mut tag_spans = Vec::new();
        let has_tag = |tag: &ArrayTag| !matches!(tag, ArrayTag::Auto(false));
        if let Some(tags) = tags.as_ref().filter(|tags| tags.iter().any(has_tag)) {
            // An environment with manual tags and/or automatic equation numbers.
            // Create node(s), the latter of which trigger CSS counter increment.
            for (row, tag) in rows.iter().zip(tags) {
                let children = match tag {
                    ArrayTag::Auto(true) => vec![self.equation_number(options)],
                    ArrayTag::Auto(false) => Vec::new(),
                    ArrayTag::Explicit(tag) => {
                        self.build_expression(tag, options, Surroundings::REAL)?
                    }
                };
                let mut span = LayoutBox::span(None, children, Some(options));
                span.depth = row.depth;
                span.height = row.height;
                tag_spans.push(VListElem::shifted(span, row.pos - offset));
            }
        }

        let col_sep = |width: f64| LayoutBox {
            content: BoxContent::Space(width),
            ..LayoutBox::default()
        };
        let mut children = Vec::new();
        let mut descriptions = col_descriptions.iter().peekable();
        let mut c = 0;
        // Continue while either there are more columns or more column
        // descriptions, so trailing separators don't get lost.
        while c < nc || descriptions.peek().is_some() {
            let mut first_separator = true;
            while let Some(AlignSpec::Separator { separator }) =
                descriptions.next_if(|spec| matches!(spec, AlignSpec::Separator { .. }))
            {
                // If there is more than one separator in a row, add a space
                // between them.
                if !first_separator {
                    children.push(col_sep(metrics.double_rule_sep));
                }
                let separator = Separator {
                    height: offset,
                    depth: total_height - offset,
                    thickness: rule_thickness,
                    is_dashed: separator == ":",
                };
                let mut line = LayoutBox::leaf(BoxContent::Separator(separator), options);
                line.margin = [-rule_thickness / 2.0; 2];
                children.push(line);
                first_separator = false;
            }
            let description = descriptions.next();
            if c >= nc {
                continue;
            }
            let (align, pregap, postgap) = match description {
                Some(AlignSpec::Align {
                    align,
                    pregap,
                    postgap,
                }) => (align.as_str(), *pregap, *postgap),
                _ => ("c", None, None),
            };

            let has_outer_space = *hskip_before_and_after == Some(true);
            if c > 0 || has_outer_space {
                let width = pregap.unwrap_or(array_col_sep);
                if width != 0.0 {
                    children.push(col_sep(width));
                }
            }

            let mut col = Vec::with_capacity(rows.len());
            for row in &mut rows {
                let Some(mut elem) = row.cells.get_mut(c).and_then(Option::take) else {
                    continue;
                };
                elem.depth = row.depth;
                elem.height = row.height;
                col.push(VListElem::shifted(elem, row.pos - offset));
            }
            let align = match align {
                "l" => Align::Left,
                "r" => Align::Right,
                _ => Align::Center,
            };
            let col = LayoutBox::span(None, vec![make_shifted_vlist(col)], None);
            children.push(col.with_align(align));

            if c < nc - 1 || has_outer_space {
                let width = postgap.unwrap_or(array_col_sep);
                if width != 0.0 {
                    children.push(col_sep(width));
                }
            }
            c += 1;
        }
        let mut table = LayoutBox::span(None, children, None);

        // Add \hline(s), if any.
        if !hlines.is_empty() {
            let mut elems = vec![VListElem::new(table)];
            for (pos, is_dashed) in hlines.into_iter().rev() {
                let line = self.make_line(rule_thickness, is_dashed, options);
                elems.push(VListElem::shifted(line, pos - offset));
            }
            table = make_shifted_vlist(elems);
        }

        if tag_spans.is_empty() {
            return Ok(LayoutBox::span(
                Some(MathClass::Ord),
                vec![table],
                Some(options),
            ));
        }
        let numbers = make_shifted_vlist(tag_spans);
        let mut numbers = LayoutBox::span(None, vec![numbers], Some(options));
        numbers.flags.insert(Flags::TAG);
        Ok(LayoutBox::fragment(vec![table, numbers]))
    }

    fn make_line(&self, thickness: f64, is_dashed: bool, options: &LayoutOptions) -> LayoutBox {
        let line = Graphic::Line {
            thickness,
            is_dashed,
        };
        LayoutBox {
            height: thickness,
            max_font_size: 1.0,
            ..LayoutBox::leaf(BoxContent::Graphic(Box::new(line)), options)
        }
    }

    /// The next number, which KaTeX leaves to a counter in its style sheet.
    fn equation_number(&self, options: &LayoutOptions) -> LayoutBox {
        let number = self.page.equations.get() + 1;
        self.page.equations.set(number);
        // To a browser the counter is a text of its own.
        let texts = [
            SmolStr::new_static("("),
            smol_str::format_smolstr!("{number}"),
            SmolStr::new_static(")"),
        ];
        let symbols = texts.map(|text| LayoutBox {
            content: BoxContent::Symbol(Symbol::new(text, FontId::MainRegular, NO_FONT_CLASS)),
            ..LayoutBox::default()
        });
        LayoutBox {
            content: BoxContent::Span(symbols.into()),
            color: options.color(),
            ..LayoutBox::default()
        }
    }
}

struct Row {
    cells: Vec<Option<LayoutBox>>,
    height: f64,
    depth: f64,
    pos: f64,
}

// ── Groups that are only made of symbols, and other small parts ─────────

fn build_spacing(text: &str, mode: Mode, options: &LayoutOptions) -> ParseResult<LayoutBox> {
    let flags = match text {
        " " | "\\ " | "\\space" => Flags::default(),
        "~" | "\\nobreakspace" => Flags::NO_BREAK,
        // Spaces based on just a CSS class.
        "\\nobreak" | "\\allowbreak" => {
            let mut space = LayoutBox::space(0.0);
            space.flags.insert(if text == "\\nobreak" {
                Flags::NO_BREAK
            } else {
                Flags::ALLOW_BREAK
            });
            return Ok(space);
        }
        _ => return Err(ParseError::msg(format!("Unknown type of space \"{text}\""))),
    };
    // Spaces are generated by adding an actual space. Each of these
    // things has an entry in the symbols table, so these will be turned
    // into appropriate outputs.
    if mode == Mode::Text {
        let mut ord = make_ord(text, mode, options, OrdKind::TextOrd)?;
        ord.flags.insert(flags);
        return Ok(ord);
    }
    let symbol = mathsym(text, mode, options, None);
    let mut space = LayoutBox::span(None, vec![symbol], Some(options));
    space.flags.insert(Flags::SPACE);
    space.flags.insert(flags);
    Ok(space)
}

fn build_verb(body: &str, star: bool, mode: Mode, options: &LayoutOptions) -> LayoutBox {
    // Converts verb group into body string.
    //
    // \verb* replaces each space with an open box \u2423
    // \verb replaces each space with a no-break space \xA0
    let new_options = options.with_style(options.style.text());
    let font = FontId::TypewriterRegular;
    let symbols = body.chars().map(|ch| {
        let mut bytes = [0; 4];
        let value = match ch {
            ' ' if star => "\u{2423}",
            ' ' => "\u{A0}",
            '~' => "\\textasciitilde",
            ch => ch.encode_utf8(&mut bytes),
        };
        let class = Some(MathClass::Ord);
        make_symbol(value, font, font, mode, Some(&new_options), class, TEXT_TT)
    });
    let mut symbols = symbols.collect();
    try_combine_chars(&mut symbols);
    let mut verb = LayoutBox::span(Some(MathClass::Ord), symbols, Some(&new_options));
    if new_options.size != options.size {
        verb.resize = Some((options.size, new_options.size));
    }
    verb
}

fn text_options(font: Option<&str>, options: &LayoutOptions) -> LayoutOptions {
    match font {
        Some("\\textrm" | "\\textnormal") => options.with_text_family(TextFamily::Roman),
        Some("\\textsf") => options.with_text_family(TextFamily::SansSerif),
        Some("\\texttt") => options.with_text_family(TextFamily::Typewriter),
        Some("\\textbf") => options.with_text_weight(TextWeight::Bold),
        Some("\\textmd") => options.with_text_weight(TextWeight::Medium),
        Some("\\textit") => options.with_text_shape(Some(TextShape::Italic)),
        Some("\\textup") => options.with_text_shape(Some(TextShape::Upright)),
        Some("\\emph") => {
            options.with_text_shape(Some(if options.shape == Some(TextShape::Italic) {
                TextShape::Upright
            } else {
                TextShape::Italic
            }))
        }
        // \text has no font of its own, and ends that of the shape.
        Some(_) => options.with_text_shape(None),
        None => *options,
    }
}

/// Glue is a concept from TeX which is a flexible space between elements in
/// either a vertical or horizontal list. In KaTeX, at least for now, it's
/// static space between elements in a horizontal layout.
fn make_glue(width: f64, options: &LayoutOptions) -> LayoutBox {
    let mut glue = LayoutBox::space(width);
    if options.style.is_tight() {
        glue.flags.insert(Flags::TIGHT);
    }
    glue
}

fn make_lap(
    side: LapSide,
    has_strut: bool,
    inner: LayoutBox,
    options: &LayoutOptions,
) -> LayoutBox {
    LayoutBox {
        class: Some(MathClass::Ord),
        height: inner.height.max(0.0),
        depth: inner.depth.max(0.0),
        max_font_size: inner.max_font_size,
        ..LayoutBox::leaf(
            BoxContent::Lap(Box::new(Lap {
                side,
                has_strut,
                inner,
            })),
            options,
        )
    }
}

/// An empty delimiter, whose space has the same width in all sizes.
fn make_null_delimiter(options: &LayoutOptions, class: Option<MathClass>) -> LayoutBox {
    use crate::layout_options::BASE_SIZE;
    LayoutBox {
        class,
        resize: (options.size != BASE_SIZE).then_some((options.size, BASE_SIZE)),
        content: BoxContent::Space(0.12),
        ..LayoutBox::default()
    }
}

/// The class of the last atom of a node, looking into fragments.
fn type_at_end(node: &LayoutBox) -> Option<MathClass> {
    match &node.content {
        BoxContent::Fragment(children) if !children.is_empty() => {
            type_at_end(&children[children.len() - 1])
        }
        _ => node.class,
    }
}

/// The symbol that a node is all about.
fn base_symbol(node: &LayoutBox) -> Option<&Symbol> {
    match node.children() {
        [child] => base_symbol(child),
        _ => node.symbol(),
    }
}

/// How many characters a wide accent goes by.
fn num_chars(base: &ParseNode) -> usize {
    match base {
        ParseNode::OrdGroup { body, .. } => body.len(),
        _ => 1,
    }
}
