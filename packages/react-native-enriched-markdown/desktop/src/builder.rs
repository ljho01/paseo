//! Turns the inline nodes of a block into text ready to be set.
//!
//! The rules are those of the web renderers in `src/web/renderers`: white space
//! collapses as in HTML, inline code is a chip, and a picture or a formula is an
//! atom in the text.

use crate::copy::Leaf;
use crate::image_source::resolve_image_source;
use crate::inline::{
    device_scale, middle_of, Align, Atom, AtomKind, Chip, InlineStyle, InlineText,
};
use crate::layout::{is_image_like, Link};
use crate::math::{formula, Refusal};
use crate::model::{
    argb_or, parse_font_weight, usable_families, AstNode, DesktopOptions, MarkdownStyle,
    ScriptStyle,
};
use react_native_gpui::host_component::TextFonts;
use std::sync::Arc;

/// The border and padding CSS gives inline code.
const CHIP_PAD_X: f32 = 4.0;
const CHIP_PAD_Y: f32 = 1.0;
const CHIP_RADIUS: f32 = 3.0;
/// The space around a browser's checkbox. The style sheet sets the one after it.
const CHECKBOX_MARGIN: f32 = 3.0;
pub(crate) const CHECKBOX_MARGIN_BEFORE: f32 = 4.0;
const CHECKBOX_MARGIN_AFTER: f32 = 6.0;
/// The colour KaTeX shows a formula in that it cannot read.
const MATH_ERROR_COLOR: u32 = 0xFFCC_0000;
/// A line height of nothing, as scripts have. Zero means the fonts' own height.
const NO_LINE_HEIGHT: f32 = f32::MIN_POSITIVE;

pub(crate) struct InlineBuilder<'a> {
    style: &'a MarkdownStyle,
    desktop: &'a DesktopOptions,
    links: &'a mut Vec<Link>,
    leaves: &'a mut Vec<Leaf>,
    /// The number of this block of text.
    block: usize,
    /// Images open on a press.
    press_images: bool,
    /// The width of the block, which no picture is wider than.
    avail_width: Option<f32>,
    text: InlineText,
    chips: u32,
    /// White space here would collapse into what is before it.
    after_space: bool,
    /// Blocks in the text are not on its lines. This takes what follows that many of them,
    /// up to the next one.
    pub stretch: usize,
    /// How many of them there were so far.
    blocks: usize,
    /// Pictures are blocks here too. See [`inner_blocks`].
    pub has_block_pictures: bool,
}

impl<'a> InlineBuilder<'a> {
    pub fn new(
        style: &'a MarkdownStyle,
        desktop: &'a DesktopOptions,
        links: &'a mut Vec<Link>,
        (leaves, block): (&'a mut Vec<Leaf>, usize),
        press_images: bool,
        avail_width: Option<f32>,
        base: InlineStyle,
        align: Align,
    ) -> Self {
        Self {
            style,
            desktop,
            links,
            leaves,
            block,
            press_images,
            avail_width,
            text: InlineText::new(base, align),
            chips: 0,
            after_space: true,
            stretch: 0,
            blocks: 0,
            has_block_pictures: false,
        }
    }

    pub fn finish(mut self) -> InlineText {
        if self.blocks > 0 {
            self.text.trim_space();
        }
        self.text
    }

    /// Records that what comes next is from `node`.
    pub fn note(&mut self, node: &AstNode) {
        let offset = self.text.text.len();
        self.leaves.push(Leaf::text(node, self.block, offset));
    }

    /// Appends `text` with its white space collapsed.
    fn push(&mut self, text: &str, style: &InlineStyle) {
        let mut start = None;
        for (index, ch) in text.char_indices() {
            let is_space = matches!(ch, ' ' | '\t' | '\n' | '\r');
            if !is_space {
                start.get_or_insert(index);
                self.after_space = false;
                continue;
            }
            if let Some(start) = start.take() {
                self.text.push(&text[start..index], style);
            }
            if !std::mem::replace(&mut self.after_space, true) {
                self.text.push(" ", style);
            }
        }
        if let Some(start) = start {
            self.text.push(&text[start..], style);
        }
    }

    fn line_break(&mut self, node: &AstNode, style: &InlineStyle) {
        self.text.trim_space();
        self.note(node);
        self.text.push("\n", style);
        self.after_space = true;
    }

    fn push_atom(&mut self, atom: Atom, style: &InlineStyle) {
        // Lines under and through text do not reach over an atom.
        let style = InlineStyle {
            underline: 0,
            strikethrough: 0,
            ..style.clone()
        };
        self.text.push_atom(atom, &style);
        self.after_space = false;
    }

    /// The box of a task, ahead of its text.
    pub fn push_checkbox(&mut self, item: &AstNode, task: usize, style: &InlineStyle) {
        self.note(item);
        let size = self.style.task_list.checkbox_size;
        let room = size + CHECKBOX_MARGIN * 2.0;
        let middle = middle_of(style);
        self.push_atom(
            Atom {
                offset: 0,
                width: CHECKBOX_MARGIN_BEFORE + size + CHECKBOX_MARGIN_AFTER,
                height: size,
                baseline: size / 2.0 + middle,
                above: room / 2.0 + middle,
                below: room / 2.0 - middle,
                label: String::new(),
                kind: AtomKind::Checkbox(task),
            },
            style,
        );
        self.after_space = true;
    }

    pub fn walk_children(&mut self, node: &AstNode, style: &InlineStyle) {
        for child in node.children_slice() {
            self.walk(child, style);
        }
    }

    pub fn walk(&mut self, node: &AstNode, style: &InlineStyle) {
        let pictures = self.has_block_pictures;
        if is_inner_block(node, pictures) {
            self.blocks += 1;
            return;
        }
        let is_outside = self.blocks != self.stretch;
        if is_outside && inner_blocks(std::slice::from_ref(node), pictures).is_empty() {
            return;
        }
        let boxed = &style.boxed_around(node.children_slice());
        match node.node_type.as_str() {
            "Text" => {
                self.note(node);
                self.push(node.content.as_deref().unwrap_or(""), style);
            }
            "SoftBreak" => {
                self.note(node);
                self.push(" ", style);
            }
            "LineBreak" => self.line_break(node, style),
            "Strong" => {
                let strong = &self.style.strong;
                let mut next = boxed.clone();
                set_family(&mut next, &strong.font_family);
                next.weight = if strong.font_weight.is_empty() {
                    700
                } else {
                    parse_font_weight(&strong.font_weight)
                };
                next.color = argb_or(
                    strong.color,
                    argb_or(self.style.paragraph.color, style.color),
                );
                self.walk_children(node, &next);
            }
            "Emphasis" => {
                let em = &self.style.em;
                let mut next = boxed.clone();
                set_family(&mut next, &em.font_family);
                next.italic =
                    em.font_style.is_empty() || em.font_style.eq_ignore_ascii_case("italic");
                next.color = argb_or(em.color, argb_or(self.style.paragraph.color, style.color));
                self.walk_children(node, &next);
            }
            "Strikethrough" => {
                let mut next = boxed.clone();
                next.strikethrough = argb_or(self.style.strikethrough.color, style.color);
                self.walk_children(node, &next);
            }
            "Underline" => {
                let mut next = boxed.clone();
                next.underline = argb_or(self.style.underline.color, style.color);
                self.walk_children(node, &next);
            }
            "Highlight" => {
                let highlight = &self.style.highlight;
                let mut next = boxed.clone();
                if highlight.color != self.style.paragraph.color {
                    next.color = argb_or(highlight.color, style.color);
                }
                next.mark = highlight.background_color;
                next.is_boxed |= next.mark >> 24 != 0;
                self.walk_children(node, &next);
            }
            "Superscript" => {
                let next = script(boxed, &self.style.superscript, 1.0);
                self.walk_children(node, &next);
            }
            "Subscript" => {
                let next = script(boxed, &self.style.subscript, -1.0);
                self.walk_children(node, &next);
            }
            "Code" => self.push_code(node, style),
            "Link" => self.push_link(node, boxed),
            "Image" => self.push_image(node, style),
            "LatexMathInline" => self.push_formula(node, style),
            _ => {
                if let Some(content) = &node.content {
                    self.note(node);
                    self.push(content, style);
                }
                self.walk_children(node, style);
            }
        }
    }

    fn push_code(&mut self, node: &AstNode, style: &InlineStyle) {
        let code = &self.style.code;
        let mut next = style.clone();
        next.family = code_family(&code.font_family);
        next.size = if code.font_size > 0.0 {
            code.font_size
        } else if code.font_scale > 0.0 {
            style.size * code.font_scale
        } else {
            style.size
        };
        if next.link.is_none() {
            next.color = argb_or(code.color, style.color);
        }
        self.chips += 1;
        next.chip = Some(Chip {
            id: self.chips,
            pad_x: CHIP_PAD_X,
            pad_y: CHIP_PAD_Y,
            radius: CHIP_RADIUS,
            background: code.background_color,
            border_color: code.border_color,
        });
        self.note(node);
        self.push(&node.plain_text(), &next);
    }

    fn push_link(&mut self, node: &AstNode, style: &InlineStyle) {
        let url = node.attr("url").unwrap_or("");
        if url.is_empty() {
            self.walk_children(node, style);
            return;
        }
        let mut next = style.clone();
        let link = &self.style.link;
        let variant = node
            .attr("linkVariant")
            .and_then(|index| self.style.link_variants.get(index.parse::<usize>().ok()?));
        let (family, color, underline, background) = match variant {
            Some(variant) => (
                &variant.font_family,
                argb_or(variant.color, link.color),
                variant.underline,
                variant.background_color,
            ),
            None => (
                &link.font_family,
                link.color,
                link.underline,
                link.background_color,
            ),
        };
        set_family(&mut next, family);
        next.color = argb_or(color, 0xFF25_63EB);
        if underline {
            next.underline = next.color;
        }
        if background >> 24 != 0 {
            next.mark = background;
            next.is_boxed = true;
        }
        next.break_anywhere = true;
        if !self.desktop.inert_links.iter().any(|inert| inert == url) {
            next.link = Some(self.links.len() as u32);
            self.links.push(Link::new(node, url));
        }
        self.walk_children(node, &next);
    }

    fn push_image(&mut self, node: &AstNode, style: &InlineStyle) {
        let Some(url) = node.attr("url").filter(|url| !url.is_empty()) else {
            return;
        };
        self.note(node);
        let label = image_label(node, url);
        let height = if self.style.inline_image.size > 0.0 {
            self.style.inline_image.size
        } else {
            style.line_height.max(style.size)
        };
        let Some(source) = resolve_image_source(url) else {
            self.push(&label, style);
            return;
        };
        let natural = self
            .desktop
            .image_sizes
            .get(url)
            .copied()
            .or_else(|| source.size());
        // Until its size is known a picture takes a square.
        let mut width = natural.map_or(height, |(w, h)| height * w / h.max(1.0));
        if let Some(avail) = self.avail_width {
            width = width.min(avail);
        }
        let middle = middle_of(style);
        self.push_atom(
            Atom {
                offset: 0,
                width,
                height,
                baseline: height / 2.0 + middle,
                above: height / 2.0 + middle,
                below: height / 2.0 - middle,
                label,
                kind: AtomKind::Image {
                    source,
                    url: url.to_string(),
                    alt_text: image_alt(node),
                    title: image_title(node),
                    pressable: self.press_images && style.link.is_none(),
                },
            },
            style,
        );
    }

    fn push_formula(&mut self, node: &AstNode, style: &InlineStyle) {
        self.note(node);
        let source = node.plain_text();
        let color = argb_or(self.style.inline_math.color, style.color);
        let formula = match formula(&source, false, style.size, 0) {
            Ok(formula) => formula,
            Err(refusal) => {
                self.push_refused_formula(refusal, &source, "$", style);
                return;
            }
        };
        // What copying writes for all of it stands for its first part.
        let mut label = format!("${source}$");
        let mut bottom = None;
        for line in &formula.lines {
            let top = line.baseline - line.above;
            let space = bottom.map_or(0.0, |bottom| top - bottom);
            if bottom.replace(line.baseline + line.below).is_some() {
                self.text.push("\n", style);
                self.after_space = true;
            }
            for base in &line.bases {
                let points = |pixels: f32| pixels / device_scale();
                let row = &formula.row;
                self.push_atom(
                    Atom {
                        offset: 0,
                        width: points(base.width),
                        height: points(base.above + base.below),
                        baseline: points(base.above),
                        above: points(base.above.max(row.above as f32)) + style.raise,
                        below: points(base.below.max(row.below as f32)) - style.raise,
                        label: std::mem::take(&mut label),
                        kind: AtomKind::Formula {
                            formula: formula.clone(),
                            base: base.clone(),
                            color,
                            space: points(space),
                        },
                    },
                    style,
                );
            }
        }
    }

    pub fn push_refused_formula(
        &mut self,
        refusal: Refusal,
        source: &str,
        delimiter: &str,
        style: &InlineStyle,
    ) {
        match refusal {
            Refusal::Error => {
                let next = InlineStyle {
                    color: MATH_ERROR_COLOR,
                    ..style.clone()
                };
                self.push(source, &next);
            }
            Refusal::Failure => self.push(&format!("{delimiter}{source}{delimiter}"), style),
        }
    }
}

fn set_family(style: &mut InlineStyle, family: &str) {
    if !family.is_empty() {
        style.family = text_family(family);
    }
}

fn installed_families(families: &str) -> Option<Arc<str>> {
    let fonts = TextFonts::installed();
    let usable = usable_families(families, |name| match &fonts {
        Some(fonts) => fonts.family(name),
        None => Some(name.to_string()),
    });
    usable.map(Arc::from)
}

/// The families of a CSS list text is set in, or the interface font.
pub(crate) fn text_family(families: &str) -> Arc<str> {
    installed_families(families).unwrap_or_default()
}

/// The families of a CSS list code is set in, or the default code font.
pub(crate) fn code_family(families: &str) -> Arc<str> {
    installed_families(families).unwrap_or_else(|| "monospace".into())
}

fn script(style: &InlineStyle, script: &ScriptStyle, direction: f32) -> InlineStyle {
    let scale = if script.font_scale > 0.0 {
        script.font_scale
    } else {
        0.75
    };
    let size = style.size * scale;
    InlineStyle {
        size,
        line_height: NO_LINE_HEIGHT,
        raise: style.raise + direction * script.baseline_offset_scale * size,
        ..style.clone()
    }
}

/// The display formulas in inline content. The parser makes blocks of those at the top of
/// a document only.
pub(crate) fn display_formulas(nodes: &[AstNode]) -> Vec<&AstNode> {
    inner_blocks(nodes, false)
}

/// The display formulas in inline content, and the `pictures` where they are blocks as well:
/// the web build has them on the lines of a paragraph only.
pub(crate) fn inner_blocks(nodes: &[AstNode], pictures: bool) -> Vec<&AstNode> {
    let mut found = Vec::new();
    for node in nodes {
        if is_inner_block(node, pictures) {
            found.push(node);
        } else {
            found.extend(inner_blocks(node.children_slice(), pictures));
        }
    }
    found
}

pub(crate) fn is_inner_block(node: &AstNode, pictures: bool) -> bool {
    node.node_type == "LatexMathDisplay" || (pictures && is_image_like(node))
}

/// What an image is described as, empty when it is not.
pub(crate) fn image_alt(node: &AstNode) -> String {
    let described = node.attr("alt").map(str::to_string);
    let alt = described.unwrap_or_else(|| node.plain_text());
    alt.trim().to_string()
}

pub(crate) fn image_title(node: &AstNode) -> Option<String> {
    let title = node.attr("title").filter(|title| !title.is_empty());
    title.map(str::to_string)
}

/// What stands for an image that cannot be shown.
pub(crate) fn image_label(node: &AstNode, url: &str) -> String {
    let alt = image_alt(node);
    if !alt.is_empty() {
        return alt;
    }
    if let Some(title) = image_title(node) {
        return title;
    }
    let path = if url.starts_with("data:") {
        ""
    } else {
        url.split(['?', '#']).next().unwrap_or("")
    };
    let name = path.rsplit('/').next().unwrap_or("");
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    if stem.is_empty() {
        "Image".to_string()
    } else {
        stem.to_string()
    }
}
