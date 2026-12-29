//! Places the blocks of a Markdown document.
//!
//! The boxes are those of the web renderers in `src/web`, which a browser lays
//! out: blocks at the top level keep both their margins, and inside a quote or a
//! list item the margins of neighbours collapse. Text is set by [`crate::inline`],
//! so a row is as tall as what stands on it.

use crate::admonition::Admonition;
use crate::builder::{
    code_family, display_formulas, image_alt, image_label, image_title, inner_blocks, text_family,
    InlineBuilder, CHECKBOX_MARGIN_BEFORE,
};
use crate::copy::{address, copy_blocks, Leaf};
use crate::image_source::{resolve_image_source, ImageFit, ImageSource};
use crate::inline::{
    ascent_of, device_scale, layout_text, text_widths, Align, InlineLayout, InlineStyle,
    InlineText, Rect,
};
use crate::math::{formula, Formula, Refusal};
use crate::model::{
    argb_or, code_key, parse_font_weight, text_align_of, AstNode, BlockStyle, MarkdownSnapshot,
    MarkdownStyle,
};
use crate::table::{column_widths, ColumnRange};
use ratex_layout::{Base, DisplayLine};
use react_native_gpui::host_component::{border_width, browser_length};
use std::sync::Arc;

/// The narrowest a document that was given no width makes a block.
const UNBOUNDED_WIDTH: f32 = 240.0;

/// A link in the text. Runs refer to it by its index in the document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub url: String,
    pub source_type: &'static str,
    pub title: Option<String>,
    /// What it reads as, or `None` when it holds more than text.
    pub text: Option<String>,
    /// The [`address`] of its node.
    pub(crate) node: usize,
}

impl Link {
    pub(crate) fn new(node: &AstNode, url: &str) -> Self {
        let is_recognized = node.attr("recognizedLink") == Some("true");
        let holds_code = node
            .children_slice()
            .iter()
            .any(|child| child.node_type == "Code");
        Self {
            url: url.to_string(),
            source_type: match (is_recognized, holds_code) {
                (true, true) => "inline-code",
                (true, false) => "text",
                (false, _) => "markdown",
            },
            title: node
                .attr("title")
                .filter(|title| !title.is_empty())
                .map(str::to_string),
            text: (!holds_atom(node)).then(|| node.plain_text()),
            node: address(node),
        }
    }
}

fn holds_atom(node: &AstNode) -> bool {
    matches!(node.node_type.as_str(), "Image" | "LatexMathInline")
        || node.children_slice().iter().any(holds_atom)
}

/// A task list item.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub index: i32,
    pub checked: bool,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LaidOutBox {
    pub rect: Rect,
    pub background: u32,
    pub border_color: u32,
    pub border_width: f32,
    pub radius: f32,
}

#[derive(Clone, Debug)]
pub struct LaidOutText {
    pub x: f32,
    pub y: f32,
    pub text: Arc<InlineLayout>,
    /// List numbers are not part of the text.
    pub selectable: bool,
    /// Where the line a press lands in starts and how wide it is, when the text
    /// does not fill it.
    pub line: Option<(f32, f32)>,
}

#[derive(Clone, Debug)]
pub struct LaidOutCode {
    pub frame: LaidOutBox,
    pub x: f32,
    pub y: f32,
    /// The width the code shows in, narrower than its text when it scrolls.
    pub width: f32,
    pub text: Arc<InlineLayout>,
    /// The code as a press reports it.
    pub code: String,
    pub language: String,
}

impl LaidOutCode {
    pub fn scrolls(&self) -> bool {
        self.text.content_width > self.width + 1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerShape {
    Disc,
    Circle,
    Square,
}

#[derive(Clone, Debug)]
pub struct LaidOutPicture {
    pub rect: Rect,
    pub source: Option<ImageSource>,
    pub fit: ImageFit,
    pub radius: f32,
    pub url: String,
    pub alt_text: String,
    /// What shows when the picture cannot.
    pub label: String,
    pub title: Option<String>,
    pub pressable: bool,
    pub link: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct LaidOutVideo {
    pub rect: Rect,
    pub background: u32,
    pub radius: f32,
    /// The link a press opens it with.
    pub link: u32,
}

#[derive(Clone, Debug)]
pub enum CellPart {
    Text {
        x: f32,
        y: f32,
        text: Arc<InlineLayout>,
    },
    Picture(LaidOutPicture),
    Formula(Arc<LaidOutFormula>),
}

/// Rectangles in a table are relative to its top left corner.
#[derive(Clone, Debug)]
pub struct LaidOutCell {
    /// The first cell of its row. Cells are stored flat, so copy reads the row
    /// breaks from here.
    pub starts_row: bool,
    pub rect: Rect,
    pub background: u32,
    pub parts: Vec<CellPart>,
}

#[derive(Clone, Debug)]
pub struct LaidOutTable {
    pub rect: Rect,
    pub content_width: f32,
    pub content_height: f32,
    pub border_color: u32,
    pub radius: f32,
    pub cells: Vec<LaidOutCell>,
    pub rules: Vec<Rect>,
}

impl LaidOutTable {
    /// Whether the table is wider than its box and scrolls sideways.
    pub fn scrolls(&self) -> bool {
        self.content_width > self.rect.width + 0.5
    }
}

/// A displayed formula. Its place is relative to its box.
#[derive(Clone, Debug)]
pub struct LaidOutFormula {
    pub rect: Rect,
    pub background: u32,
    pub color: u32,
    pub formula: Arc<Formula>,
    /// Its parts, each with the left end of its baseline.
    pub bases: Vec<(f32, f32, Base)>,
    pub content_width: f32,
    pub content_height: f32,
}

impl LaidOutFormula {
    /// What a browser highlights of it.
    pub fn highlights(&self) -> Vec<Rect> {
        let bases = self.bases.iter();
        bases
            .flat_map(|(x, y, base)| {
                let texts = self.formula.highlights(base);
                texts.map(|text| text.moved(*x, *y))
            })
            .collect()
    }

    pub fn scrolls(&self) -> bool {
        self.content_width > self.rect.width + 0.5
    }
}

#[derive(Clone, Debug)]
pub enum LaidOutItem {
    Text(LaidOutText),
    Box(LaidOutBox),
    Marker {
        rect: Rect,
        shape: MarkerShape,
        color: u32,
    },
    Code(LaidOutCode),
    Table(LaidOutTable),
    Formula(Arc<LaidOutFormula>),
    Picture(LaidOutPicture),
    Video(LaidOutVideo),
    Embed(LaidOutEmbed),
}

/// The room of a code block that JavaScript draws something else in.
#[derive(Clone, Debug)]
pub struct LaidOutEmbed {
    pub rect: Rect,
    pub code: String,
}

/// A block with a control in its corner.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlBlock {
    pub kind: ControlBlockKind,
    pub rect: Rect,
    /// What copying it writes: the code, or the quote's body as Markdown.
    pub text: String,
    /// The quote's body as HTML.
    pub html: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlBlockKind {
    Code,
    Quote,
}

#[derive(Clone, Debug, Default)]
pub struct LaidOutDocument {
    /// Identifies the Markdown this was laid out from, whatever the width, so a
    /// selection survives a relayout and is dropped when the text changes.
    pub content_hash: u64,
    pub selectable: bool,
    /// ARGB, `0` when the app did not choose one.
    pub selection_color: u32,
    pub scrollbar_color: u32,
    pub width: f32,
    /// What a view takes that is only as wide as its content.
    pub fitted_width: f32,
    pub height: f32,
    pub items: Vec<LaidOutItem>,
    pub links: Vec<Link>,
    pub tasks: Vec<Task>,
    /// Tasks toggle on a press.
    pub toggles_tasks: bool,
    pub presses_code: bool,
    pub presses_images: bool,
    /// Blocks show their control without the pointer over them.
    pub shows_all_controls: bool,
    pub task_colors: TaskColors,
    /// In the order they start, an outer block before the ones in it.
    pub blocks: Vec<ControlBlock>,
    /// The items JavaScript draws something over: an embed, or the code that shows
    /// until it does.
    pub embeds: Vec<usize>,
    /// What the text was made from, in its order.
    pub(crate) leaves: Vec<Leaf>,
    /// The blocks of text a browser puts a blank line ahead of when it copies, once
    /// for each line. The one after the last is ahead of what follows the document.
    pub(crate) blank_lines: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TaskColors {
    pub checked: u32,
    pub border: u32,
    pub mark: u32,
}

/// The part of a task's atom its box is drawn in. The rest is the space around it.
pub(crate) fn checkbox_box(atom: Rect) -> Rect {
    Rect {
        x: atom.x + CHECKBOX_MARGIN_BEFORE,
        width: atom.height,
        ..atom
    }
}

/// Which trailing margins a block drops.
#[derive(Clone, Copy, PartialEq)]
enum Trim {
    Nothing,
    /// Its own, as the last block of a quote does.
    Own,
    /// Its own and that of every block that ends where it does, as the last block
    /// of a document does.
    Chain,
}

/// Where a block stands.
#[derive(Clone, Copy)]
struct Place {
    x: f32,
    width: Option<f32>,
    parent: Parent,
    /// How many lists are around it.
    lists: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Parent {
    Document,
    Quote,
    /// The style of the list applies, and only the item's first paragraph shares
    /// a line with its marker.
    ListItem {
        is_lead: bool,
    },
}

/// A stack of blocks being filled.
struct Stack {
    y: f32,
    /// The margin under the last block, not yet applied.
    margin: f32,
    collapses: bool,
    is_empty: bool,
}

impl Stack {
    fn new(y: f32, collapses: bool) -> Self {
        Self {
            y,
            margin: 0.0,
            collapses,
            is_empty: true,
        }
    }

    /// The top of the next block.
    fn begin(&mut self, margin_top: f32) -> f32 {
        let margin_top = margin_top.max(0.0);
        self.y += if self.collapses {
            self.margin.max(margin_top)
        } else if self.is_empty {
            0.0
        } else {
            self.margin + margin_top
        };
        self.margin = 0.0;
        self.is_empty = false;
        self.y
    }

    fn end(&mut self, height: f32, margin_bottom: f32) {
        self.y += height;
        self.margin = margin_bottom.max(0.0);
    }

    /// The stack of what is in the next block. One in the document is a box that holds
    /// the margins of its content in. Inside another block they collapse with its own
    /// and with those of its neighbours.
    fn enter(&mut self, margin_top: f32, is_boxed: bool) -> Self {
        if is_boxed {
            return Stack::new(self.begin(margin_top), true);
        }
        Stack {
            margin: self.margin.max(margin_top),
            ..*self
        }
    }

    fn leave(&mut self, inner: Self, margin_bottom: f32, is_boxed: bool) {
        if is_boxed {
            self.end(inner.y + inner.margin - self.y, margin_bottom);
        } else {
            self.end(inner.y - self.y, margin_bottom.max(inner.margin));
        }
    }
}

struct LayoutEngine<'a> {
    snapshot: &'a MarkdownSnapshot,
    style: &'a MarkdownStyle,
    doc: LaidOutDocument,
    /// The baseline of the first text since a list item began, for its marker.
    baseline: Option<f32>,
    /// The widest block, which is as wide as a document that was given no width.
    widest: f32,
    /// Some text would use more room.
    is_wrapped: bool,
    /// How many blocks of text there are so far, as the selection counts them.
    text_blocks: usize,
    /// The height that the bar takes from a block that scrolls sideways, zero where
    /// bars are drawn over the content.
    scroll_bar: f32,
    /// How many equations have a number so far.
    equations: u32,
}

impl<'a> LayoutEngine<'a> {
    fn new(snapshot: &'a MarkdownSnapshot, style: &'a MarkdownStyle, scroll_bar: f32) -> Self {
        let tasks = &style.task_list;
        Self {
            snapshot,
            style,
            doc: LaidOutDocument {
                content_hash: snapshot.content_hash,
                selectable: snapshot.selectable,
                selection_color: snapshot.selection_color,
                scrollbar_color: snapshot.desktop.scrollbar_color,
                toggles_tasks: snapshot.enable_task_list_item_toggle,
                presses_code: snapshot.enable_code_block_press,
                presses_images: snapshot.enable_image_press,
                shows_all_controls: snapshot.desktop.all_blocks,
                task_colors: TaskColors {
                    checked: tasks.checked_color,
                    border: tasks.border_color,
                    mark: tasks.checkmark_color,
                },
                ..Default::default()
            },
            baseline: None,
            widest: 0.0,
            is_wrapped: false,
            text_blocks: 0,
            scroll_bar,
            equations: 0,
        }
    }

    fn style(&self) -> &'a MarkdownStyle {
        self.style
    }

    fn text_color(&self) -> u32 {
        argb_or(self.style().paragraph.color, 0xFF11_1827)
    }

    fn block_style(&self, block: &BlockStyle) -> InlineStyle {
        InlineStyle {
            family: text_family(&block.font_family),
            size: positive_or(block.font_size, 15.0),
            weight: parse_font_weight(&block.font_weight),
            color: argb_or(block.color, self.text_color()),
            line_height: block.line_height.max(0.0),
            ..Default::default()
        }
    }

    fn list_style(&self) -> InlineStyle {
        let list = &self.style().list;
        InlineStyle {
            family: text_family(&list.font_family),
            size: positive_or(list.font_size, 15.0),
            weight: parse_font_weight(&list.font_weight),
            color: argb_or(list.color, self.text_color()),
            line_height: list.line_height.max(0.0),
            ..Default::default()
        }
    }

    fn builder(
        &mut self,
        base: InlineStyle,
        align: Align,
        width: Option<f32>,
    ) -> InlineBuilder<'_> {
        InlineBuilder::new(
            self.style,
            &self.snapshot.desktop,
            &mut self.doc.links,
            (&mut self.doc.leaves, self.text_blocks),
            self.snapshot.enable_image_press,
            width,
            base,
            align,
        )
    }

    /// Adds text at `(x, y)` and returns its height.
    fn push_text(&mut self, text: InlineText, x: f32, y: f32, width: Option<f32>) -> f32 {
        if text.is_empty() {
            self.drop_leaves_of_no_text();
            return 0.0;
        }
        self.text_blocks += 1;
        let text = layout_text(text, width);
        self.note_baseline(y, &text);
        self.widest = self.widest.max(x + text.content_width);
        self.is_wrapped |= text.is_wrapped;
        let height = text.height;
        self.doc.items.push(LaidOutItem::Text(LaidOutText {
            x,
            y,
            text,
            selectable: true,
            line: None,
        }));
        height
    }

    /// Forgets where nodes are in a text that is not shown.
    fn drop_leaves_of_no_text(&mut self) {
        let block = self.text_blocks;
        let kept = self.doc.leaves.iter().rposition(|leaf| leaf.block < block);
        let from = kept.map_or(0, |last| last + 1);
        let mut index = 0;
        self.doc.leaves.retain(|leaf| {
            index += 1;
            index <= from || leaf.is_gap()
        });
    }

    /// Records that a browser copies a blank line for the space below this place.
    fn note_blank_line(&mut self, is_spaced: bool) {
        if is_spaced {
            self.doc.blank_lines.push(self.text_blocks);
        }
    }

    /// Records a node that shows no text of its own, ahead of what it is drawn as.
    fn note_gap(&mut self, node: &AstNode) {
        let item = self.doc.items.len();
        self.doc
            .leaves
            .push(Leaf::gap(node, self.text_blocks, item));
    }

    fn note_baseline(&mut self, y: f32, text: &InlineLayout) {
        if text.row_count() > 0 {
            self.baseline.get_or_insert(y + text.first_baseline());
        }
    }

    fn blocks(&mut self, nodes: &'a [AstNode], stack: &mut Stack, place: Place, trim: Trim) {
        let last = nodes.iter().rposition(|node| node.node_type != "BlankLine");
        for (index, node) in nodes.iter().enumerate() {
            let trim = if Some(index) == last {
                trim
            } else {
                Trim::Nothing
            };
            self.block(node, stack, place, trim);
        }
    }

    fn block(&mut self, node: &'a AstNode, stack: &mut Stack, place: Place, trim: Trim) {
        let style = self.style();
        let below = |margin: f32| if trim == Trim::Nothing { margin } else { 0.0 };
        match node.node_type.as_str() {
            "BlankLine" => {
                let count = node
                    .attr("count")
                    .and_then(|count| count.parse::<f32>().ok())
                    .unwrap_or(0.0);
                if count > 0.0 {
                    stack.begin(0.0);
                    stack.end(count * style.paragraph.line_height, 0.0);
                }
            }
            "Paragraph" => self.paragraph(node, stack, place, trim),
            "Heading" => {
                let level = node.attr("level").and_then(|level| level.parse().ok());
                let heading = style.heading_style(level.unwrap_or(1));
                let mut base = self.block_style(heading);
                if heading.font_weight.is_empty() {
                    base.weight = 700;
                }
                let align = align_of(&heading.text_align);
                let blocks = inner_blocks(node.children_slice(), true);
                if !blocks.is_empty() {
                    let is_boxed = place.parent == Parent::Document;
                    let mut inner = stack.enter(heading.margin_top, is_boxed);
                    let text = (&base, align);
                    self.text_with_blocks(&blocks, text, &mut inner, place, trim, |builder| {
                        builder.has_block_pictures = true;
                        builder.walk_children(node, &base);
                    });
                    stack.leave(inner, below(heading.margin_bottom), is_boxed);
                    return;
                }
                let y = stack.begin(heading.margin_top);
                let mut builder = self.builder(base.clone(), align, place.width);
                builder.walk_children(node, &base);
                let text = builder.finish();
                let height = self.push_text(text, place.x, y, place.width);
                stack.end(height, below(heading.margin_bottom));
            }
            "UnorderedList" | "OrderedList" => self.list(node, stack, place, trim),
            "Blockquote" | "Admonition" => self.quote(node, stack, place, trim),
            "CodeBlock" => {
                let y = stack.begin(style.code_block.margin_top);
                let height = self.code(node, y, place);
                stack.end(height, below(style.code_block.margin_bottom));
            }
            "LatexMathDisplay" => {
                let y = stack.begin(style.math.margin_top);
                let around = InlineStyle {
                    // It is not in a paragraph, whose line height it would go by.
                    line_height: match place.parent {
                        Parent::Document => 0.0,
                        Parent::Quote => style.blockquote.line_height,
                        Parent::ListItem { .. } => style.list.line_height,
                    },
                    ..self.block_style(&style.paragraph)
                };
                let height = self.formula(node, y, place, &around);
                stack.end(height, below(style.math.margin_bottom));
            }
            "Table" => {
                let y = stack.begin(style.table.margin_top);
                let height = self.table(node, y, place);
                stack.end(height, below(style.table.margin_bottom));
            }
            "ThematicBreak" => {
                let rule = &style.thematic_break;
                self.note_gap(node);
                let y = stack.begin(rule.margin_top);
                let height = positive_or(rule.height, 1.0);
                self.doc.items.push(LaidOutItem::Box(LaidOutBox {
                    rect: Rect {
                        x: place.x,
                        y,
                        width: place.width.unwrap_or(UNBOUNDED_WIDTH),
                        height,
                    },
                    background: argb_or(rule.color, 0xFFE2_E8F0),
                    ..Default::default()
                }));
                stack.end(height, below(rule.margin_bottom));
            }
            "Image" => {
                let y = stack.begin(style.image.margin_top);
                let height = self.image(node, y, place, None);
                stack.end(height, below(style.image.margin_bottom));
            }
            "Video" => {
                let Some(url) = node.attr("url").filter(|url| !url.is_empty()) else {
                    return;
                };
                self.note_gap(node);
                let y = stack.begin(style.video.margin_top);
                let width = place.width.unwrap_or(UNBOUNDED_WIDTH);
                let height = width / positive_or(style.video.aspect_ratio, 16.0 / 9.0);
                self.doc.links.push(Link::new(node, url));
                self.doc.items.push(LaidOutItem::Video(LaidOutVideo {
                    rect: Rect {
                        x: place.x,
                        y,
                        width,
                        height,
                    },
                    background: argb_or(style.video.background_color, 0xFF00_0000),
                    radius: style.video.border_radius,
                    link: self.doc.links.len() as u32 - 1,
                }));
                self.widest = self.widest.max(place.x + width);
                stack.end(height, below(style.video.margin_bottom));
            }
            _ if node.content.is_some() => self.paragraph(node, stack, place, trim),
            _ => self.blocks(node.children_slice(), stack, place, trim),
        }
    }

    fn paragraph(&mut self, node: &'a AstNode, stack: &mut Stack, place: Place, trim: Trim) {
        let style = self.style();
        let children = node.children_slice();
        let (base, top, bottom) = match place.parent {
            Parent::ListItem { is_lead: true } => (self.list_style(), 0.0, 0.0),
            Parent::ListItem { is_lead: false } => {
                (self.list_style(), style.list.item_spacing, 0.0)
            }
            Parent::Document | Parent::Quote => (
                self.block_style(&style.paragraph),
                style.paragraph.margin_top,
                style.paragraph.margin_bottom,
            ),
        };
        // A browser copies a blank line for a margin of half the text's size, and the
        // web build has one below every paragraph an item goes on with.
        let is_spaced = match place.parent {
            Parent::ListItem { is_lead } => !is_lead && node.attr("tight") != Some("true"),
            _ => bottom * 2.0 >= base.size,
        };
        if let [only] = children {
            if only.node_type == "Image" {
                self.block(only, stack, place, trim);
                self.note_blank_line(is_spaced);
                return;
            }
        }
        let bottom = if trim == Trim::Nothing { bottom } else { 0.0 };
        if !children.is_empty() && children.iter().all(is_image_like) {
            let mut inner = Stack::new(stack.begin(top), true);
            for child in children {
                let y = inner.begin(style.image.margin_top);
                let height = self.linked_image(child, y, place);
                inner.end(height, style.image.margin_bottom);
            }
            let trailing = if trim == Trim::Chain {
                0.0
            } else {
                inner.margin
            };
            stack.end(inner.y - stack.y, bottom.max(trailing));
            self.note_blank_line(is_spaced);
            return;
        }
        let align = align_of(&style.paragraph.text_align);
        let formulas = display_formulas(children);
        if !formulas.is_empty() {
            let is_boxed = place.parent == Parent::Document;
            let mut inner = stack.enter(top, is_boxed);
            let text = (&base, align);
            self.text_with_blocks(&formulas, text, &mut inner, place, trim, |builder| {
                builder.walk(node, &base);
            });
            stack.leave(inner, bottom, is_boxed);
            self.note_blank_line(is_spaced);
            return;
        }
        let y = stack.begin(top);
        let mut builder = self.builder(base.clone(), align, place.width);
        builder.walk(node, &base);
        let text = builder.finish();
        let height = self.push_text(text, place.x, y, place.width);
        self.note_blank_line(is_spaced);
        stack.end(height, bottom);
    }

    /// Lays out inline content with formulas and pictures in it that are blocks between its
    /// lines.
    fn text_with_blocks(
        &mut self,
        blocks: &[&'a AstNode],
        (base, align): (&InlineStyle, Align),
        stack: &mut Stack,
        place: Place,
        trim: Trim,
        fill: impl Fn(&mut InlineBuilder<'_>),
    ) {
        let math = &self.style().math;
        let image = &self.style().image;
        for stretch in 0..=blocks.len() {
            let mut builder = self.builder(base.clone(), align, place.width);
            builder.stretch = stretch;
            fill(&mut builder);
            let text = builder.finish();
            if text.is_empty() {
                self.drop_leaves_of_no_text();
            } else {
                let y = stack.begin(0.0);
                let height = self.push_text(text, place.x, y, place.width);
                stack.end(height, 0.0);
            }
            let Some(block) = blocks.get(stretch) else {
                break;
            };
            if is_image_like(block) {
                let y = stack.begin(image.margin_top);
                let height = self.linked_image(block, y, place);
                stack.end(height, image.margin_bottom);
            } else {
                let y = stack.begin(math.margin_top);
                let height = self.formula(block, y, place, base);
                stack.end(height, math.margin_bottom);
            }
        }
        if trim == Trim::Chain {
            stack.margin = 0.0;
        }
    }

    fn list(&mut self, node: &'a AstNode, stack: &mut Stack, place: Place, trim: Trim) {
        let list = &self.style().list;
        let items = node.children_slice();
        let is_nested = matches!(place.parent, Parent::ListItem { .. });
        let has_tasks = items.iter().any(is_task);
        let (top, bottom, indent) = if is_nested {
            (list.item_spacing, 0.0, list.margin_left)
        } else if has_tasks {
            (list.margin_top, list.margin_bottom, 0.0)
        } else {
            (list.margin_top, list.margin_bottom, list.margin_left)
        };
        let start = node
            .attr("start")
            .and_then(|start| start.parse::<i64>().ok())
            .unwrap_or(1);
        let is_ordered = node.node_type == "OrderedList";
        let is_boxed = place.parent == Parent::Document;
        let mut rows = stack.enter(top, is_boxed);
        let inner = Place {
            x: place.x + indent,
            width: place.width.map(|width| (width - indent).max(1.0)),
            parent: Parent::ListItem { is_lead: true },
            lists: place.lists + 1,
        };
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                // An item is a box of its own only in name: its margin collapses with
                // that of the block it starts with.
                rows.margin = rows.margin.max(list.item_spacing.max(0.0));
            }
            let is_last = index + 1 == items.len();
            let marker = if is_task(item) {
                None
            } else if is_ordered {
                Some(Marker::Number(start + index as i64))
            } else {
                Some(Marker::Symbol(match inner.lists {
                    1 => MarkerShape::Disc,
                    2 => MarkerShape::Circle,
                    _ => MarkerShape::Square,
                }))
            };
            let trim = if is_last && trim == Trim::Chain {
                Trim::Chain
            } else {
                Trim::Nothing
            };
            self.list_item(item, marker, &mut rows, inner, trim);
        }
        let bottom = if trim == Trim::Nothing { bottom } else { 0.0 };
        stack.leave(rows, bottom, is_boxed);
    }

    fn list_item(
        &mut self,
        item: &'a AstNode,
        marker: Option<Marker>,
        rows: &mut Stack,
        place: Place,
        trim: Trim,
    ) {
        let before = self.baseline.take();
        let style = self.list_style();
        let children = item.children_slice();
        // Bare inline nodes, which a parser may leave in a tight item, are its line.
        let (lead, rest) = match children.first() {
            Some(first) if is_block(first) && !is_list(first) => (Some(first), &children[1..]),
            Some(first) if is_list(first) => (None, children),
            _ => (None, children),
        };
        let task = is_task(item).then(|| {
            self.doc.tasks.push(Task {
                index: self.doc.tasks.len() as i32,
                checked: item.attr("taskChecked") == Some("true"),
                text: item.plain_text(),
            });
            self.doc.tasks.len() - 1
        });
        let mut rest = rest;
        let text_of_lead: Option<&'a [AstNode]> = match lead {
            Some(lead) if lead.node_type == "Paragraph" && !holds_only_images(lead) => {
                Some(lead.children_slice())
            }
            Some(_) => None,
            None => {
                let inline = rest.iter().take_while(|node| !is_block(node)).count();
                let (inline, blocks) = rest.split_at(inline);
                rest = blocks;
                (!inline.is_empty()).then_some(inline)
            }
        };
        if task.is_some() || text_of_lead.is_some() {
            let mut base = style.clone();
            if let Some(task) = task.filter(|task| self.doc.tasks[*task].checked) {
                let tasks = &self.style().task_list;
                base.color = argb_or(tasks.checked_text_color, base.color);
                if tasks.checked_strikethrough {
                    base.strikethrough = base.color;
                }
                debug_assert!(self.doc.tasks[task].checked);
            }
            let nodes = text_of_lead.unwrap_or_default();
            // The line of an item is an inline element, and not a block like other paragraphs.
            let base = base.boxed_around(nodes);
            let fill = |builder: &mut InlineBuilder<'_>| {
                if let Some(task) = task.filter(|_| builder.stretch == 0) {
                    builder.push_checkbox(item, task, &base);
                }
                for node in nodes {
                    builder.walk(node, &base);
                }
            };
            let formulas = display_formulas(nodes);
            if formulas.is_empty() {
                let y = rows.begin(0.0);
                let mut builder = self.builder(style.clone(), Align::Start, place.width);
                fill(&mut builder);
                let text = builder.finish();
                let height = self.push_text(text, place.x, y, place.width);
                rows.end(height, 0.0);
            } else {
                let trim = if rest.is_empty() { trim } else { Trim::Nothing };
                let text = (&style, Align::Start);
                self.text_with_blocks(&formulas, text, rows, place, trim, fill);
            }
        }
        if let Some(lead) = lead.filter(|_| text_of_lead.is_none()) {
            let trim = if rest.is_empty() { trim } else { Trim::Nothing };
            self.block(lead, rows, place, trim);
        }
        let below = Place {
            parent: Parent::ListItem { is_lead: false },
            ..place
        };
        if children.is_empty() && task.is_none() {
            // An empty item still has the line its marker is on.
            let y = rows.begin(0.0);
            let line = self.empty_line(&style);
            self.note_baseline(y, &line);
            rows.end(line.height, 0.0);
        }
        self.blocks(rest, rows, below, trim);
        if let (Some(marker), Some(baseline)) = (marker, self.baseline) {
            self.marker(marker, &style, place.x, baseline);
        }
        self.baseline = before.or(self.baseline);
    }

    /// The line a block with no text of its own still has.
    fn empty_line(&self, style: &InlineStyle) -> Arc<InlineLayout> {
        let mut text = InlineText::new(style.clone(), Align::Start);
        text.push("\u{200b}", style);
        layout_text(text, None)
    }

    /// Draws a marker outside its item, as far from the text as a browser does.
    fn marker(&mut self, marker: Marker, style: &InlineStyle, x: f32, baseline: f32) {
        match marker {
            Marker::Symbol(shape) => {
                // Blink works these out in whole device pixels.
                let scale = crate::inline::device_scale();
                let ascent = (ascent_of(style) * scale).round();
                let offset = (ascent * 2.0 / 3.0).trunc();
                let size = ((offset + 1.0) / 2.0).trunc();
                let top = (3.0 * (ascent - offset) / 2.0).trunc();
                self.doc.items.push(LaidOutItem::Marker {
                    rect: Rect {
                        x: x - (offset + 7.0) / scale,
                        y: baseline + (top - ascent) / scale,
                        width: size / scale,
                        height: size / scale,
                    },
                    shape,
                    color: style.color,
                });
            }
            Marker::Number(number) => {
                let style = InlineStyle {
                    tabular: true,
                    ..style.clone()
                };
                let mut text = InlineText::new(style.clone(), Align::Start);
                text.push(&format!("{number}.\u{a0}"), &style);
                let text = layout_text(text, None);
                self.doc.items.push(LaidOutItem::Text(LaidOutText {
                    x: x - text.content_width,
                    y: baseline - text.first_baseline(),
                    text,
                    selectable: false,
                    line: None,
                }));
            }
        }
    }

    fn quote(&mut self, node: &'a AstNode, stack: &mut Stack, place: Place, trim: Trim) {
        let quote = &self.style().blockquote;
        let admonition = (node.node_type == "Admonition")
            .then(|| Admonition::named(node.attr("admonitionType").unwrap_or("note")));
        let (bar, background) = match admonition {
            Some(admonition) => {
                let colors = admonition.colors(&quote.admonitions);
                (colors.color, colors.background_color)
            }
            None => (quote.border_color, quote.background_color),
        };
        let y = stack.begin(quote.margin_top);
        let room = self.snapshot.desktop.control_room;
        let (mut top, mut right) = (quote.padding, quote.padding);
        if admonition.is_none() {
            top = positive_or(room.top, top);
            right = positive_or(room.right, right);
        }
        let line = border_width(quote.border_width);
        let left = line + quote.gap_width + quote.padding;
        let frame = self.doc.items.len();
        let block = self.doc.blocks.len();
        self.doc.items.push(LaidOutItem::Box(LaidOutBox::default()));
        self.doc.items.push(LaidOutItem::Box(LaidOutBox::default()));
        if admonition.is_none() {
            let copied = copy_blocks(node.children_slice(), &self.snapshot.desktop);
            self.doc.blocks.push(ControlBlock {
                kind: ControlBlockKind::Quote,
                rect: Rect::default(),
                text: copied.plain,
                html: copied.html,
            });
            // For the web build's copy button, which is ahead of the text.
            self.note_blank_line(true);
        }
        let inner = Place {
            x: place.x + left,
            width: place.width.map(|width| (width - left - right).max(1.0)),
            parent: Parent::Quote,
            lists: place.lists,
        };
        let mut content = Stack::new(y + top, true);
        if let Some(admonition) = admonition {
            self.doc.leaves.push(Leaf::text(node, self.text_blocks, 0));
            let height = self.admonition_title(admonition, bar, inner, content.y);
            content.end(height, (quote.font_size * 0.4).round());
        }
        let own = if trim == Trim::Chain { trim } else { Trim::Own };
        self.blocks(node.children_slice(), &mut content, inner, own);
        let height = content.y + content.margin + quote.padding - y;
        let width = place
            .width
            .unwrap_or_else(|| (self.widest - place.x + right).max(left + right));
        let rect = Rect {
            x: place.x,
            y,
            width,
            height,
        };
        self.widest = self.widest.max(rect.right());
        self.doc.items[frame] = LaidOutItem::Box(LaidOutBox {
            rect,
            background,
            radius: quote.border_radius,
            ..Default::default()
        });
        self.doc.items[frame + 1] = LaidOutItem::Box(LaidOutBox {
            rect: Rect {
                width: line,
                ..rect
            },
            background: bar,
            ..Default::default()
        });
        if admonition.is_none() {
            self.doc.blocks[block].rect = rect;
        }
        let bottom = match trim {
            Trim::Chain => 0.0,
            // On the web a quote with a control has a wrapper, and the rule that trims the
            // last block of a quote trims that instead.
            Trim::Own if admonition.is_some() => 0.0,
            Trim::Own | Trim::Nothing => quote.margin_bottom,
        };
        stack.end(height, bottom);
    }

    /// The icon and the name of an admonition's type.
    fn admonition_title(
        &mut self,
        admonition: Admonition,
        color: u32,
        place: Place,
        y: f32,
    ) -> f32 {
        let x = place.x;
        let quote = &self.style().blockquote;
        let size = positive_or(quote.font_size, 15.0);
        let icon = size.ceil();
        let height = icon.max(size * 1.2);
        self.doc.items.push(LaidOutItem::Picture(LaidOutPicture {
            rect: Rect {
                x,
                y: y + (height - icon) / 2.0,
                width: icon,
                height: icon,
            },
            source: Some(admonition.icon(color)),
            fit: ImageFit::Contain,
            radius: 0.0,
            url: String::new(),
            alt_text: String::new(),
            label: String::new(),
            title: None,
            pressable: false,
            link: None,
        }));
        let style = InlineStyle {
            family: text_family(&quote.font_family),
            size,
            weight: 700,
            color,
            line_height: size * 1.2,
            ..Default::default()
        };
        let mut title = InlineText::new(style.clone(), Align::Start);
        title.push(admonition.title(), &style);
        let title_x = x + icon + (icon * 0.4).round();
        self.push_text(title, title_x, y + (height - size * 1.2) / 2.0, None);
        if let Some(LaidOutItem::Text(title)) = self.doc.items.last_mut() {
            title.line = place.width.map(|width| (x, width));
        }
        height
    }

    fn code(&mut self, node: &'a AstNode, y: f32, place: Place) -> f32 {
        let block = &self.style().code_block;
        let options = &self.snapshot.desktop;
        let source = node.plain_text();
        let code = source.strip_suffix('\n').unwrap_or(&source);
        if is_embed(node, &options.embeds.language) {
            let height = options.embeds.heights.get(self.doc.embeds.len());
            self.doc.embeds.push(self.doc.items.len());
            if let Some(height) = height.copied().flatten() {
                // It has no leaf: like Electron, a selection across it copies nothing for it.
                self.doc.items.push(LaidOutItem::Embed(LaidOutEmbed {
                    rect: Rect {
                        x: place.x,
                        y,
                        width: place.width.unwrap_or(0.0),
                        height,
                    },
                    code: code.to_string(),
                }));
                return height;
            }
        }
        let base = InlineStyle {
            family: code_family(&block.font_family),
            size: positive_or(block.font_size, 13.0),
            weight: parse_font_weight(&block.font_weight),
            color: argb_or(block.color, self.text_color()),
            line_height: block.line_height.max(0.0),
            ..Default::default()
        };
        let mut text = InlineText::new(base.clone(), Align::Start);
        match options.code_tokens.get(&code_key(code)) {
            Some(tokens) => push_tokens(&mut text, code, tokens, &base, |role| {
                block.syntax_colors.color_for(role, base.color)
            }),
            None => {
                let mut cursor = 0;
                for &(start, end, role) in node.tokens.as_deref().unwrap_or_default() {
                    let (start, end) = (start.min(code.len()), end.min(code.len()));
                    let is_whole = code.is_char_boundary(start) && code.is_char_boundary(end);
                    if start < cursor || end <= start || !is_whole {
                        continue;
                    }
                    text.push(&code[cursor..start], &base);
                    let color = block.syntax_colors.color_for(role, base.color);
                    let style = InlineStyle {
                        color,
                        ..base.clone()
                    };
                    text.push(&code[start..end], &style);
                    cursor = end;
                }
                text.push(&code[cursor..], &base);
            }
        }
        let border = border_width(block.border_width);
        let left = block.padding + border;
        let right = positive_or(options.control_room.right, block.padding) + border;
        let top = positive_or(options.control_room.top, block.padding) + border;
        let room = place.width.map(|width| (width - left - right).max(1.0));
        let text = layout_text(text, room.filter(|_| options.wrap_code));
        let view = room.unwrap_or(text.content_width);
        let height = top + text.height + block.padding + border;
        let rect = Rect {
            x: place.x,
            y,
            width: place.width.unwrap_or(view + left + right),
            height,
        };
        self.note_baseline(y + top, &text);
        self.widest = self.widest.max(rect.right());
        let copied = without_trailing_blank_lines(&source).to_string();
        self.doc.blocks.push(ControlBlock {
            kind: ControlBlockKind::Code,
            rect,
            text: copied.clone(),
            html: String::new(),
        });
        self.doc.leaves.push(Leaf::text(node, self.text_blocks, 0));
        self.text_blocks += 1;
        self.note_blank_line(true);
        self.doc.items.push(LaidOutItem::Code(LaidOutCode {
            frame: LaidOutBox {
                rect,
                background: block.background_color,
                border_color: block.border_color,
                border_width: border,
                radius: block.border_radius,
            },
            x: place.x + left,
            y: y + top,
            width: view,
            text,
            code: copied,
            language: node.attr("language").unwrap_or("").to_string(),
        }));
        height
    }

    /// A display formula, whose source looks like the text `around` it if KaTeX refuses it.
    fn formula(&mut self, node: &'a AstNode, y: f32, place: Place, around: &InlineStyle) -> f32 {
        let formula = match self.display_formula(node) {
            Ok(formula) => formula,
            Err(refusal) => return self.refused_formula(node, refusal, y, place, around),
        };
        let natural_width = natural_formula_width(&formula) + self.style().math.padding * 2.0;
        let width = place.width.unwrap_or(natural_width);
        let laid_out = self.place_formula(formula, place.x, y, width);
        if let Some((_, baseline, _)) = laid_out.bases.first() {
            self.baseline.get_or_insert(y + baseline);
        }
        self.widest = self.widest.max(place.x + width);
        let height = laid_out.rect.height;
        self.doc.items.push(LaidOutItem::Formula(laid_out));
        height
    }

    fn display_formula(&mut self, node: &AstNode) -> Result<Arc<Formula>, Refusal> {
        let style = self.style();
        let em = positive_or(style.math.font_size, style.paragraph.font_size);
        let formula = formula(&node.plain_text(), true, em, self.equations)?;
        self.note_gap(node);
        self.equations += formula.equations;
        Ok(formula)
    }

    fn place_formula(
        &self,
        formula: Arc<Formula>,
        x: f32,
        y: f32,
        width: f32,
    ) -> Arc<LaidOutFormula> {
        let math = &self.style().math;
        let align = align_of(&math.text_align);
        let points = |pixels: f32| pixels / device_scale();
        // Blink cuts what is halved to 64ths of a pixel.
        let unit = points(1.0 / 64.0);
        let ends = formula.lines.iter().map(|line| {
            let before = line.bases.iter().scan(0.0, |start, base| {
                let end = *start + base.right;
                *start += base.width;
                Some(end)
            });
            points(before.fold(0.0, f32::max))
        });
        // What is too wide leaves no room to its right.
        let content_width = math.padding + ends.fold(0.0, f32::max);
        let bottom = |line: &DisplayLine| line.baseline + line.below;
        let above = points(formula.lines[0].above);
        let text_height = above + points(formula.lines.last().map_or(0.0, bottom));
        let content_height = math.padding * 2.0 + text_height;
        let mut height = content_height;
        if content_width > width + 0.5 {
            height += self.scroll_bar;
        }

        let room = width - math.padding * 2.0;
        let mut bases = Vec::new();
        for line in &formula.lines {
            let free = (room - line_width(line)).max(0.0);
            let mut x = math.padding
                + match align {
                    Align::Start => 0.0,
                    Align::Center => ((free / unit).round() / 2.0).floor() * unit,
                    Align::End => free,
                };
            for base in &line.bases {
                let baseline = math.padding + above + points(line.baseline);
                bases.push((x, baseline, base.clone()));
                x += points(base.width);
            }
        }
        if let Some(tag) = &formula.tag {
            let x = math.padding + room - points(tag.base.width);
            let baseline = math.padding + above + points(tag.baseline);
            bases.push((x, baseline, tag.base.clone()));
        }
        Arc::new(LaidOutFormula {
            rect: Rect {
                x,
                y,
                width,
                height,
            },
            background: math.background_color,
            color: argb_or(math.color, self.text_color()),
            formula,
            bases,
            content_width,
            content_height,
        })
    }

    fn refused_formula(
        &mut self,
        node: &AstNode,
        refusal: Refusal,
        y: f32,
        place: Place,
        around: &InlineStyle,
    ) -> f32 {
        let math = &self.style().math;
        let width = place
            .width
            .map(|width| (width - math.padding * 2.0).max(1.0));
        let text = self.refused_source(node, refusal, width, around);
        let frame = self.doc.items.len();
        self.doc.items.push(LaidOutItem::Box(LaidOutBox::default()));
        let text_height = self.push_text(text, place.x + math.padding, y + math.padding, width);
        let height = text_height + math.padding * 2.0;
        self.doc.items[frame] = LaidOutItem::Box(LaidOutBox {
            rect: Rect {
                x: place.x,
                y,
                width: place.width.unwrap_or(self.widest - place.x),
                height,
            },
            background: math.background_color,
            ..Default::default()
        });
        height
    }

    /// What stands for a display formula that KaTeX refuses.
    fn refused_source(
        &mut self,
        node: &AstNode,
        refusal: Refusal,
        width: Option<f32>,
        around: &InlineStyle,
    ) -> InlineText {
        let math = &self.style().math;
        let base = InlineStyle {
            size: positive_or(math.font_size, self.style().paragraph.font_size),
            color: argb_or(math.color, self.text_color()),
            ..around.clone()
        };
        let align = align_of(&math.text_align);
        let mut builder = self.builder(base.clone(), align, width);
        builder.note(node);
        builder.push_refused_formula(refusal, node.plain_text().trim(), "$$", &base);
        builder.finish()
    }

    /// An image, or a link around one, as a block.
    fn linked_image(&mut self, node: &'a AstNode, y: f32, place: Place) -> f32 {
        let mut node = node;
        let mut link = None;
        while node.node_type == "Link" {
            if let Some(url) = node.attr("url").filter(|url| !url.is_empty()) {
                self.doc.links.push(Link::new(node, url));
                link = Some(self.doc.links.len() as u32 - 1);
            }
            node = &node.children_slice()[0];
        }
        self.image(node, y, place, link)
    }

    fn image(&mut self, node: &'a AstNode, y: f32, place: Place, link: Option<u32>) -> f32 {
        let Some(picture) = self.picture(node, place.x, y, place.width, link) else {
            return 0.0;
        };
        self.note_gap(node);
        let rect = picture.rect;
        self.widest = self.widest.max(rect.right());
        self.doc.items.push(LaidOutItem::Picture(picture));
        rect.height
    }

    fn picture(
        &self,
        node: &AstNode,
        x: f32,
        y: f32,
        width: Option<f32>,
        link: Option<u32>,
    ) -> Option<LaidOutPicture> {
        let url = node.attr("url").filter(|url| !url.is_empty())?;
        let image = &self.style().image;
        let width = width.unwrap_or(UNBOUNDED_WIDTH);
        // An aspect ratio wins over a greatest height, and that over a height.
        let height = if image.aspect_ratio > 0.0 {
            width / image.aspect_ratio
        } else if image.max_height > 0.0 {
            image.max_height
        } else {
            positive_or(image.height, 180.0)
        };
        Some(LaidOutPicture {
            rect: Rect {
                x,
                y,
                width,
                height,
            },
            source: resolve_image_source(url),
            fit: ImageFit::from_resize_mode(
                &image.resize_mode,
                image.aspect_ratio > 0.0 || image.max_height > 0.0,
            ),
            radius: image.border_radius,
            url: url.to_string(),
            alt_text: image_alt(node),
            label: image_label(node, url),
            title: image_title(node),
            pressable: self.snapshot.enable_image_press && link.is_none(),
            link,
        })
    }

    fn table(&mut self, node: &'a AstNode, y: f32, place: Place) -> f32 {
        let table = &self.style().table;
        let math = &self.style().math;
        let mut rows: Vec<(Option<usize>, &'a AstNode)> = Vec::new();
        let mut body_rows = 0;
        for part in node.children_slice() {
            let is_head = part.node_type == "TableHead";
            for row in part.children_slice() {
                rows.push((
                    if is_head {
                        None
                    } else {
                        body_rows += 1;
                        Some(body_rows - 1)
                    },
                    row,
                ));
            }
        }
        let columns = rows
            .iter()
            .map(|(_, row)| row.children_slice().len())
            .max()
            .unwrap_or(0);
        if columns == 0 {
            return 0.0;
        }
        // Neighbouring cells share a border, so each cell has half of it.
        let border = border_width(table.border_width);
        let pad_x = table.cell_padding_horizontal + border / 2.0;
        let pad_y = table.cell_padding_vertical + border / 2.0;
        let mut ranges = vec![ColumnRange::default(); columns];
        let mut prepared: Vec<Vec<Vec<CellContent<'a>>>> = Vec::with_capacity(rows.len());
        for (body_row, row) in &rows {
            let mut cells = Vec::with_capacity(columns);
            for (column, cell) in row.children_slice().iter().enumerate() {
                let parts = self.cell_content(cell, body_row.is_none());
                let (mut least, mut most) = (0.0f32, 0.0f32);
                for part in &parts {
                    let (part_least, part_most) = match part {
                        CellContent::Text(text) => text_widths(text),
                        CellContent::Formula(formula) => {
                            let width = natural_formula_width(formula) + math.padding * 2.0;
                            (width, width)
                        }
                        CellContent::RefusedFormula(text) => {
                            let (least, most) = text_widths(text);
                            (least + math.padding * 2.0, most + math.padding * 2.0)
                        }
                        CellContent::Image(node) => (0.0, self.natural_image_width(node)),
                    };
                    least = least.max(part_least);
                    most = most.max(part_most);
                }
                ranges[column].cover(least + pad_x * 2.0, most + pad_x * 2.0);
                cells.push(parts);
            }
            prepared.push(cells);
        }
        let fills = table.align.is_empty();
        let widths = column_widths(&ranges, place.width.map(|width| width - border), fills);
        let content_width = widths.iter().sum::<f32>() + border;
        let mut cells = Vec::with_capacity(columns * rows.len());
        let mut tops = vec![0.0];
        let mut row_top = border / 2.0;
        for ((body_row, _), row) in rows.iter().zip(prepared) {
            let background = match body_row {
                None => table.header_background_color,
                Some(row) if row % 2 == 0 => table.row_even_background_color,
                Some(_) => table.row_odd_background_color,
            };
            let first = cells.len();
            let mut heights = Vec::with_capacity(columns);
            let mut x = border / 2.0;
            for (column, content) in row.into_iter().enumerate() {
                let inner = (widths[column] - pad_x * 2.0).max(1.0);
                let (parts, height) = self.cell_parts(content, x + pad_x, inner);
                heights.push(height);
                cells.push(LaidOutCell {
                    starts_row: column == 0,
                    rect: Rect {
                        x,
                        y: row_top,
                        width: widths[column],
                        height: 0.0,
                    },
                    background,
                    parts,
                });
                x += widths[column];
            }
            let row_height = heights.iter().copied().fold(0.0, f32::max) + pad_y * 2.0;
            for (cell, height) in cells[first..].iter_mut().zip(heights) {
                cell.rect.height = row_height;
                let top = row_top + (row_height - height) / 2.0;
                for part in &mut cell.parts {
                    match part {
                        CellPart::Text { y, .. } => *y += top,
                        CellPart::Picture(picture) => picture.rect.y += top,
                        CellPart::Formula(formula) => Arc::make_mut(formula).rect.y += top,
                    }
                }
            }
            row_top += row_height;
            tops.push(row_top - border / 2.0);
        }
        let content_height = row_top + border / 2.0;
        let rules = table_rules(&widths, &tops, border, content_width);
        let width = match place.width {
            Some(width) if fills => width,
            Some(width) => content_width.min(width),
            None => content_width,
        };
        let free = place.width.map_or(0.0, |room| (room - width).max(0.0));
        let height = if content_width > width + 0.5 {
            content_height + self.scroll_bar
        } else {
            content_height
        };
        let rect = Rect {
            x: place.x
                + match table.align.as_str() {
                    "center" => browser_length(free / 2.0),
                    "right" => free,
                    _ => 0.0,
                },
            y,
            width,
            height,
        };
        self.widest = self.widest.max(rect.right());
        self.doc.items.push(LaidOutItem::Table(LaidOutTable {
            rect,
            content_width,
            content_height,
            border_color: table.border_color,
            radius: table.border_radius,
            cells,
            rules,
        }));
        height
    }

    /// The text of a cell, cut where an image or a display formula stands in a block of its own.
    fn cell_content(&mut self, cell: &'a AstNode, is_header: bool) -> Vec<CellContent<'a>> {
        let table = &self.style().table;
        let family = if is_header && !table.header_font_family.is_empty() {
            &table.header_font_family
        } else {
            &table.font_family
        };
        let base = InlineStyle {
            family: text_family(family),
            size: positive_or(table.font_size, 15.0),
            weight: if is_header {
                700
            } else {
                parse_font_weight(&table.font_weight)
            },
            color: if is_header {
                argb_or(table.header_text_color, self.text_color())
            } else {
                argb_or(table.color, self.text_color())
            },
            line_height: table.line_height.max(0.0),
            ..Default::default()
        };
        let align = align_of(cell.attr("align").unwrap_or(""));
        let mut parts = Vec::new();
        let first_block = self.text_blocks;
        let blocks = inner_blocks(cell.children_slice(), true);
        for stretch in 0..=blocks.len() {
            let mut builder = self.builder(base.clone(), align, None);
            builder.stretch = stretch;
            builder.has_block_pictures = true;
            builder.walk_children(cell, &base);
            let text = builder.finish();
            if text.text.trim().is_empty() {
                self.drop_leaves_of_no_text();
            } else {
                self.text_blocks += 1;
                parts.push(CellContent::Text(text));
            }
            let Some(block) = blocks.get(stretch) else {
                break;
            };
            if is_image_like(block) {
                self.note_gap(block);
                parts.push(CellContent::Image(block));
                continue;
            }
            parts.push(match self.display_formula(block) {
                Ok(formula) => CellContent::Formula(formula),
                Err(refusal) => {
                    let text = self.refused_source(block, refusal, None, &base);
                    self.text_blocks += 1;
                    CellContent::RefusedFormula(text)
                }
            });
        }
        if self.text_blocks == first_block {
            self.doc.leaves.push(Leaf::blank_cell(cell, first_block));
            self.text_blocks += 1;
        }
        parts
    }

    /// Places a cell's content under itself from zero, and returns its height.
    fn cell_parts(
        &mut self,
        content: Vec<CellContent<'a>>,
        x: f32,
        width: f32,
    ) -> (Vec<CellPart>, f32) {
        let image = &self.style().image;
        let math = &self.style().math;
        let mut stack = Stack::new(0.0, true);
        let mut parts = Vec::with_capacity(content.len());
        for part in content {
            match part {
                CellContent::Text(text) => {
                    let y = stack.begin(0.0);
                    let text = layout_text(text, Some(width));
                    stack.end(text.height, 0.0);
                    parts.push(CellPart::Text { x, y, text });
                }
                CellContent::Formula(formula) => {
                    let y = stack.begin(math.margin_top);
                    let formula = self.place_formula(formula, x, y, width);
                    stack.end(formula.rect.height, math.margin_bottom);
                    parts.push(CellPart::Formula(formula));
                }
                CellContent::RefusedFormula(text) => {
                    let y = stack.begin(math.margin_top);
                    let width = (width - math.padding * 2.0).max(1.0);
                    let text = layout_text(text, Some(width));
                    stack.end(text.height + math.padding * 2.0, math.margin_bottom);
                    parts.push(CellPart::Text {
                        x: x + math.padding,
                        y: y + math.padding,
                        text,
                    });
                }
                CellContent::Image(node) => {
                    let y = stack.begin(image.margin_top);
                    let mut node = node;
                    let mut link = None;
                    while node.node_type == "Link" {
                        if let Some(url) = node.attr("url").filter(|url| !url.is_empty()) {
                            self.doc.links.push(Link::new(node, url));
                            link = Some(self.doc.links.len() as u32 - 1);
                        }
                        node = &node.children_slice()[0];
                    }
                    let Some(picture) = self.picture(node, x, y, Some(width), link) else {
                        continue;
                    };
                    stack.end(picture.rect.height, image.margin_bottom);
                    parts.push(CellPart::Picture(picture));
                }
            }
        }
        (parts, stack.y + stack.margin)
    }

    /// How wide a cell with this image would like to be.
    fn natural_image_width(&self, node: &AstNode) -> f32 {
        let mut node = node;
        while node.node_type == "Link" {
            node = &node.children_slice()[0];
        }
        let height = self.style().image.height;
        let size = node.attr("url").and_then(|url| {
            let given = self.snapshot.desktop.image_sizes.get(url).copied();
            given.or_else(|| resolve_image_source(url)?.size())
        });
        size.map_or(height, |(w, h)| height * w / h.max(1.0))
    }

    fn run(mut self, max_width: Option<f32>) -> LaidOutDocument {
        let is_followed = self.snapshot.desktop.is_followed;
        let trim = if self.snapshot.allow_trailing_margin || is_followed {
            Trim::Nothing
        } else {
            Trim::Chain
        };
        let mut stack = Stack::new(0.0, false);
        let place = Place {
            x: 0.0,
            width: max_width,
            parent: Parent::Document,
            lists: 0,
        };
        self.blocks(self.snapshot.ast.children_slice(), &mut stack, place, trim);
        let fitted = self.widest.ceil();
        self.doc.width = max_width.unwrap_or(fitted);
        self.doc.fitted_width = if self.is_wrapped {
            self.doc.width
        } else {
            fitted.min(self.doc.width)
        };
        let below = if is_followed { 0.0 } else { stack.margin };
        self.doc.height = stack.y + below;
        self.doc
    }
}

fn line_width(line: &DisplayLine) -> f32 {
    line.bases.iter().map(|base| base.width).sum::<f32>() / device_scale()
}

/// How wide a display formula is without the room around it.
fn natural_formula_width(formula: &Formula) -> f32 {
    formula.lines.iter().map(line_width).fold(0.0, f32::max)
}

enum CellContent<'a> {
    Text(InlineText),
    Formula(Arc<Formula>),
    RefusedFormula(InlineText),
    Image(&'a AstNode),
}

enum Marker {
    Symbol(MarkerShape),
    Number(i64),
}

/// The lines between and around the cells. None lies over another, because the
/// colour may let what is under it through.
fn table_rules(widths: &[f32], tops: &[f32], border: f32, width: f32) -> Vec<Rect> {
    if border <= 0.0 {
        return Vec::new();
    }
    let mut rules: Vec<Rect> = tops
        .iter()
        .map(|&y| Rect {
            x: 0.0,
            y,
            width,
            height: border,
        })
        .collect();
    let mut x = 0.0;
    for column in 0..=widths.len() {
        for pair in tops.windows(2) {
            rules.push(Rect {
                x,
                y: pair[0] + border,
                width: border,
                height: (pair[1] - pair[0] - border).max(0.0),
            });
        }
        x += widths.get(column).copied().unwrap_or(0.0);
    }
    rules
}

fn without_trailing_blank_lines(code: &str) -> &str {
    let mut rest = code;
    while let Some(line) = rest.trim_end_matches([' ', '\t']).strip_suffix('\n') {
        rest = line.strip_suffix('\r').unwrap_or(line);
    }
    rest
}

/// Appends code the app highlighted: each token is its length in base 36, over
/// UTF-16 units, and a letter, `A` for plain text and the roles from `B` on.
fn push_tokens(
    text: &mut InlineText,
    code: &str,
    tokens: &str,
    base: &InlineStyle,
    color_of: impl Fn(u8) -> u32,
) {
    let mut rest = code;
    let mut length = 0;
    for byte in tokens.bytes() {
        if !byte.is_ascii_uppercase() {
            length = length * 36 + char::from(byte).to_digit(36).unwrap_or(0) as usize;
            continue;
        }
        let mut units = 0;
        let end = rest
            .char_indices()
            .find(|(_, ch)| {
                units += ch.len_utf16();
                units > length
            })
            .map_or(rest.len(), |(end, _)| end);
        let color = match byte {
            b'A' => base.color,
            role => color_of(role - b'B'),
        };
        text.push(
            &rest[..end],
            &InlineStyle {
                color,
                ..base.clone()
            },
        );
        rest = &rest[end..];
        length = 0;
    }
    text.push(rest, base);
}

fn positive_or(value: f32, fallback: f32) -> f32 {
    if value > 0.0 {
        value
    } else {
        fallback
    }
}

fn align_of(align: &str) -> Align {
    use react_native_gpui::host_component::RichTextAlign;
    match text_align_of(align) {
        RichTextAlign::Center => Align::Center,
        RichTextAlign::Right => Align::End,
        _ => Align::Start,
    }
}

pub(crate) fn is_task(item: &AstNode) -> bool {
    item.attr("isTask") == Some("true")
}

fn is_list(node: &AstNode) -> bool {
    matches!(node.node_type.as_str(), "UnorderedList" | "OrderedList")
}

/// The language is the first word after the fence, in any case.
fn is_embed(node: &AstNode, language: &str) -> bool {
    let info = node.attr("language").unwrap_or("");
    let name = info.split_whitespace().next().unwrap_or("");
    !language.is_empty() && name.eq_ignore_ascii_case(language)
}

pub(crate) fn is_block(node: &AstNode) -> bool {
    matches!(
        node.node_type.as_str(),
        "Paragraph"
            | "Heading"
            | "Blockquote"
            | "Admonition"
            | "UnorderedList"
            | "OrderedList"
            | "CodeBlock"
            | "ThematicBreak"
            | "BlankLine"
            | "LatexMathDisplay"
            | "Table"
            | "Video"
    )
}

/// An image, or a link around nothing but one.
pub(crate) fn is_image_like(node: &AstNode) -> bool {
    match node.node_type.as_str() {
        "Image" => true,
        "Link" => matches!(node.children_slice(), [only] if is_image_like(only)),
        _ => false,
    }
}

pub(crate) fn holds_only_images(paragraph: &AstNode) -> bool {
    let children = paragraph.children_slice();
    !children.is_empty() && children.iter().all(is_image_like)
}

/// `scroll_bar` is the room that the bar under a table or a formula takes.
pub fn layout_document(
    snapshot: &MarkdownSnapshot,
    max_width: Option<f32>,
    scroll_bar: f32,
) -> LaidOutDocument {
    let mut style = snapshot.style.clone();
    style.set_lengths(browser_length);
    LayoutEngine::new(snapshot, &style, scroll_bar).run(max_width)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const PNG: &str = "data:image/png;base64,iVBORw0KGgo=";

    /// Without fonts a character is 10 wide.
    fn document(children: Value, extra: Value) -> LaidOutDocument {
        let block = json!({ "fontSize": 20.0, "lineHeight": 20.0, "marginBottom": 16.0 });
        let mut snapshot = json!({
            "ast": { "type": "Document", "children": children },
            "style": {
                "paragraph": block,
                "h1": { "fontSize": 40.0, "lineHeight": 50.0, "marginBottom": 16.0 },
                "list": { "fontSize": 20.0, "lineHeight": 20.0, "marginBottom": 16.0, "marginLeft": 20.0 },
                "blockquote": { "fontSize": 20.0, "lineHeight": 20.0, "marginBottom": 16.0,
                    "borderWidth": 3.0, "gapWidth": 8.0, "padding": 12.0 },
                "codeBlock": { "fontSize": 20.0, "lineHeight": 20.0, "marginBottom": 16.0,
                    "padding": 12.0, "syntaxColors": { "keyword": 0xFF11_1111u32, "number": 0xFF22_2222u32 } },
                "image": { "height": 320.0, "marginBottom": 16.0, "resizeMode": "contain", "borderRadius": 8.0 },
                "math": { "fontSize": 20.0, "padding": 8.0, "marginBottom": 16.0, "textAlign": "center" },
            },
        });
        for (name, value) in extra.as_object().expect("options") {
            snapshot[name] = value.clone();
        }
        let snapshot: MarkdownSnapshot = serde_json::from_value(snapshot).expect("snapshot");
        layout_document(&snapshot, Some(300.0), 0.0)
    }

    fn text(content: &str) -> Value {
        json!({ "type": "Text", "content": content })
    }

    fn paragraph(children: Value) -> Value {
        json!({ "type": "Paragraph", "children": children })
    }

    fn image(url: &str) -> Value {
        json!({ "type": "Image", "attributes": { "url": url, "alt": "chart" } })
    }

    fn code(content: &str) -> Value {
        json!({ "type": "CodeBlock", "content": content })
    }

    fn texts(doc: &LaidOutDocument) -> Vec<&LaidOutText> {
        doc.items
            .iter()
            .filter_map(|item| match item {
                LaidOutItem::Text(text) => Some(text),
                _ => None,
            })
            .collect()
    }

    fn picture(doc: &LaidOutDocument) -> &LaidOutPicture {
        doc.items
            .iter()
            .find_map(|item| match item {
                LaidOutItem::Picture(picture) => Some(picture),
                _ => None,
            })
            .expect("a picture")
    }

    fn code_block(doc: &LaidOutDocument) -> &LaidOutCode {
        doc.items
            .iter()
            .find_map(|item| match item {
                LaidOutItem::Code(code) => Some(code),
                _ => None,
            })
            .expect("a code block")
    }

    /// Each run of the block's text with its colour.
    fn colored(code: &LaidOutCode) -> Vec<(String, u32)> {
        let content = &code.text.text;
        let mut start = 0;
        content
            .runs
            .iter()
            .map(|run| {
                let text = content.text[start..start + run.len].to_string();
                start += run.len;
                (text, run.style.color)
            })
            .collect()
    }

    #[test]
    fn blocks_follow_each_other_with_one_gap_and_none_after_the_last() {
        let blocks = json!([
            { "type": "Heading", "attributes": { "level": "1" }, "children": [text("Title")] },
            paragraph(json!([text("one")])),
            paragraph(json!([text("two")])),
        ]);
        let doc = document(blocks, json!({}));
        let tops: Vec<f32> = texts(&doc).iter().map(|text| text.y).collect();
        assert_eq!(tops, [0.0, 66.0, 102.0]);
        assert_eq!(doc.height, 122.0);
    }

    #[test]
    fn a_list_indents_its_items_and_numbers_them_from_its_start() {
        let item = |content: &str| json!({ "type": "ListItem", "children": [paragraph(json!([text(content)]))] });
        let doc = document(
            json!([{ "type": "OrderedList", "attributes": { "start": "9" },
                "children": [item("nine"), item("ten")] }]),
            json!({}),
        );
        let all = texts(&doc);
        let numbers: Vec<&str> = all
            .iter()
            .filter(|text| !text.selectable)
            .map(|text| text.text.text.text.trim())
            .collect();
        assert_eq!(numbers, ["9.", "10."]);
        assert!(all
            .iter()
            .filter(|text| text.selectable)
            .all(|text| text.x == 20.0));
    }

    /// The top of the paragraph "after" that follows `block`.
    fn top_after(block: Value) -> f32 {
        let doc = document(json!([block, paragraph(json!([text("after")]))]), json!({}));
        let last = texts(&doc).last().map(|text| text.y);
        last.expect("the paragraph")
    }

    fn list(children: Value) -> Value {
        json!({ "type": "UnorderedList", "children": [{ "type": "ListItem", "children": children }] })
    }

    fn quote(children: Value) -> Value {
        json!({ "type": "Blockquote", "children": children })
    }

    #[test]
    fn a_list_keeps_the_margin_of_the_block_it_ends_with() {
        let line = || paragraph(json!([text("line")]));
        let code_height = 12.0 + 20.0 + 12.0;
        assert_eq!(top_after(list(json!([line()]))), 20.0 + 16.0);
        let with_code = list(json!([line(), code("x\n")]));
        assert_eq!(top_after(with_code.clone()), 20.0 + code_height + 32.0);
        // Only the list of the document holds it in: the margins of nested ones collapse.
        let nested = list(json!([line(), with_code.clone()]));
        assert_eq!(top_after(nested), 40.0 + code_height + 32.0);
        let quoted = quote(json!([with_code.clone()]));
        let quoted_height = 12.0 + 20.0 + code_height + 16.0 + 12.0;
        assert_eq!(top_after(quoted), quoted_height + 16.0);
        // At the end of a view it stays only when more of the document is in another one.
        let ends = |desktop: Value| {
            let blocks = json!([with_code]);
            document(blocks, json!({ "desktop": desktop })).height
        };
        assert_eq!(ends(json!({})), 20.0 + code_height);
        assert_eq!(
            ends(json!({ "isFollowed": true })),
            20.0 + code_height + 16.0
        );
    }

    #[test]
    fn a_nested_list_adds_its_gap_once_however_deep_its_first_item_is() {
        let spaced = json!({ "style": { "list": { "lineHeight": 20.0, "itemSpacing": 4.0 } } });
        let line = || paragraph(json!([text("line")]));
        let one = document(
            json!([list(json!([list(json!([line()]))]))]),
            spaced.clone(),
        );
        let two = document(
            json!([list(json!([list(json!([list(json!([line()]))]))]))]),
            spaced,
        );
        assert_eq!(texts(&one)[0].y, texts(&two)[0].y);
    }

    #[test]
    fn a_quote_trims_its_last_block_unless_that_is_a_quote() {
        let line = || paragraph(json!([text("line")]));
        let height = 12.0 + 20.0 + 12.0;
        assert_eq!(top_after(quote(json!([line()]))), height + 16.0);
        let nested = || quote(json!([quote(json!([line()]))]));
        assert_eq!(top_after(nested()), 12.0 + height + 16.0 + 12.0 + 16.0);
        // Nothing is below the last block of a document, whatever it is in.
        assert_eq!(
            document(json!([nested()]), json!({})).height,
            12.0 + height + 12.0
        );
    }

    #[test]
    fn code_takes_the_tokens_the_app_sends_over_the_bridges_own() {
        // Lengths are UTF-16 units: the emoji is two of them.
        let source = "let 😀 = 12\n";
        let block = json!([{ "type": "CodeBlock", "content": source, "tokens": [[0, 1, 0]] }]);
        let key = code_key("let 😀 = 12");
        let sent = json!({ "desktop": { "codeTokens": { key: "3B6A2E" } } });
        let doc = document(block.clone(), sent);
        let plain = code_block(&doc).text.text.strut.color;
        assert_eq!(
            colored(code_block(&doc)),
            [
                ("let".to_string(), 0xFF11_1111),
                (" 😀 = ".to_string(), plain),
                ("12".to_string(), 0xFF22_2222),
            ]
        );
        let doc = document(block, json!({}));
        assert_eq!(colored(code_block(&doc))[0], ("l".to_string(), 0xFF11_1111));
    }

    #[test]
    fn the_name_of_code_is_the_one_javascript_computes() {
        // The same case is in the app's code-fences.test.ts.
        assert_eq!(code_key("let 😀 = 12\n한글"), "14:6b309b1b");
    }

    #[test]
    fn code_wraps_short_of_its_control_or_scrolls() {
        let line = "wwwwwwwww ".repeat(4);
        let block = json!([code(&line)]);
        let wrapped = document(
            block.clone(),
            json!({ "desktop": { "wrapCode": true, "controlRoom": { "right": 40.0 } } }),
        );
        let wrapped = code_block(&wrapped);
        assert_eq!(wrapped.width, 300.0 - 12.0 - 40.0);
        assert!(!wrapped.scrolls());
        assert_eq!(wrapped.frame.rect.height, 12.0 + 2.0 * 20.0 + 12.0);
        let long = document(block, json!({}));
        assert!(code_block(&long).scrolls());
        assert_eq!(code_block(&long).frame.rect.height, 12.0 + 20.0 + 12.0);
    }

    #[test]
    fn copying_code_leaves_out_the_blank_lines_at_its_end() {
        let doc = document(json!([code("a\n\n  b  \n \t\n\r\n\n")]), json!({}));
        assert_eq!(doc.blocks[0].text, "a\n\n  b  ");
    }

    #[test]
    fn code_and_quotes_have_a_control_and_the_outer_block_comes_first() {
        let doc = document(
            json!([{ "type": "Blockquote", "children": [paragraph(json!([text("said")])), code("x\n")] }]),
            json!({}),
        );
        let blocks: Vec<(ControlBlockKind, &str)> = doc
            .blocks
            .iter()
            .map(|block| (block.kind, block.text.as_str()))
            .collect();
        assert_eq!(
            blocks,
            [
                (ControlBlockKind::Quote, "said\n\n```\nx\n```"),
                (ControlBlockKind::Code, "x"),
            ]
        );
    }

    #[test]
    fn an_inert_link_is_text_in_the_colour_of_a_link() {
        let link = |url: &str| json!({ "type": "Link", "attributes": { "url": url }, "children": [text("go")] });
        let doc = document(
            json!([paragraph(json!([
                link("later:"),
                text(" "),
                link("https://example.com")
            ]))]),
            json!({ "desktop": { "inertLinks": ["later:"] } }),
        );
        assert_eq!(doc.links.len(), 1);
        assert_eq!(doc.links[0].url, "https://example.com");
        let runs = &texts(&doc)[0].text.text.runs;
        assert_eq!(runs[0].style.color, runs[2].style.color);
        assert_eq!((runs[0].style.link, runs[2].style.link), (None, Some(0)));
    }

    #[test]
    fn a_picture_alone_in_a_paragraph_is_a_block() {
        let doc = document(
            json!([paragraph(json!([image("https://example.com/a.png")]))]),
            json!({}),
        );
        let picture = picture(&doc);
        assert_eq!((picture.rect.width, picture.rect.height), (300.0, 320.0));
        assert_eq!(picture.radius, 8.0);
        assert_eq!(picture.alt_text, "chart");
    }

    #[test]
    fn a_picture_in_a_heading_is_a_block_between_its_lines() {
        let badge = json!({ "type": "Link", "attributes": { "url": "https://a.b" },
            "children": [image("https://a.b/badge.png")] });
        let line = json!([
            text("one "),
            image("https://a.b/c.png"),
            text(" two "),
            badge
        ]);
        let heading =
            json!({ "type": "Heading", "attributes": { "level": "1" }, "children": line });
        let doc = document(json!([heading, paragraph(json!([text("end")]))]), json!({}));
        let lines: Vec<(&str, f32)> = texts(&doc)
            .iter()
            .map(|line| (line.text.text.text.as_str(), line.y))
            .collect();
        let pictures: Vec<(Option<u32>, f32)> = doc
            .items
            .iter()
            .filter_map(|item| match item {
                LaidOutItem::Picture(picture) => Some((picture.link, picture.rect.y)),
                _ => None,
            })
            .collect();

        assert_eq!(lines, [("one", 0.0), ("two", 386.0), ("end", 788.0)]);
        assert_eq!(pictures, [(None, 50.0), (Some(0), 436.0)]);
    }

    #[test]
    fn a_picture_the_view_may_not_read_shows_its_label() {
        for url in ["local/missing.png", "/etc/passwd"] {
            let doc = document(json!([image(url)]), json!({}));
            let has_source = doc.items.iter().any(
                |item| matches!(item, LaidOutItem::Picture(picture) if picture.source.is_some()),
            );
            assert!(!has_source, "{url} must not load");
        }
        let doc = document(
            json!([paragraph(json!([
                text("before "),
                image("local/a.png"),
                text(" after")
            ]))]),
            json!({}),
        );
        assert_eq!(texts(&doc)[0].text.text.text, "before chart after");
    }

    #[test]
    fn a_task_reports_its_text_with_the_labels_of_its_pictures() {
        let doc = document(
            json!([{ "type": "UnorderedList", "children": [{
                "type": "ListItem",
                "attributes": { "isTask": "true", "taskChecked": "true" },
                "children": [paragraph(json!([text("ship "), image(PNG)]))],
            }] }]),
            json!({}),
        );
        assert_eq!(
            doc.tasks,
            [Task {
                index: 0,
                checked: true,
                text: "ship chart".to_string()
            }]
        );
    }

    fn display(source: &str) -> Value {
        json!({ "type": "LatexMathDisplay", "children": [text(source)] })
    }

    fn formulas(doc: &LaidOutDocument) -> Vec<&LaidOutFormula> {
        let formulas = doc.items.iter().filter_map(|item| match item {
            LaidOutItem::Formula(formula) => Some(&**formula),
            _ => None,
        });
        formulas.collect()
    }

    #[test]
    fn a_formula_is_centred_and_a_wide_one_scrolls_from_its_start() {
        let doc = document(
            json!([display("a"), display(&"x+".repeat(60)), display("\\frac{")]),
            json!({}),
        );
        let [short, long] = formulas(&doc)[..] else {
            panic!("the broken formula shows its source");
        };
        let width = short.content_width - 8.0;
        assert!((short.bases[0].0 - (300.0 - width) / 2.0).abs() < 0.01);
        assert!(!short.scrolls());
        assert!(long.scrolls());
        assert_eq!(long.bases[0].0, 8.0);
        assert_eq!(texts(&doc)[0].text.text.text, "\\frac{");
    }

    #[test]
    fn a_formula_that_shows_nothing_is_an_empty_block() {
        let empty = display("\\def\\a{}\\a");
        let doc = document(json!([empty, paragraph(json!([empty]))]), json!({}));
        assert!(formulas(&doc)
            .iter()
            .all(|formula| formula.bases.is_empty()));
        assert_eq!(formulas(&doc).len(), 2);
    }

    #[test]
    fn a_display_formula_in_inline_content_is_a_block_between_its_lines() {
        let line = json!([
            text("one "),
            { "type": "Strong", "children": [text("two "), display("a"), text(" three")] },
            text(" four"),
        ]);
        let of = |doc: &LaidOutDocument| -> Vec<(String, f32)> {
            let texts = texts(doc);
            let lines = texts.iter().filter(|text| text.selectable);
            lines
                .map(|line| (line.text.text.text.trim_end().to_string(), line.y))
                .collect()
        };
        let expected = |top: f32, height: f32| {
            [
                ("one two".to_string(), top),
                ("three four".to_string(), top + 20.0 + height + 16.0),
            ]
        };

        let doc = document(json!([paragraph(line.clone())]), json!({}));
        let formula = formulas(&doc)[0];
        assert_eq!(formula.rect.y, 20.0);
        assert_eq!(of(&doc), expected(0.0, formula.rect.height));

        let item = json!({ "type": "ListItem", "children": line });
        let list = json!({ "type": "UnorderedList", "children": [item] });
        let quote = json!({ "type": "Blockquote", "children": [list] });
        let doc = document(json!([quote]), json!({}));
        let formula = formulas(&doc)[0];
        let top = formula.rect.y - 20.0;
        assert_eq!(of(&doc), expected(top, formula.rect.height));
    }

    #[test]
    fn the_margin_of_a_formula_collapses_with_that_of_its_paragraph() {
        let formula = paragraph(json!([display("a")]));
        let quote =
            json!({ "type": "Blockquote", "children": [formula, paragraph(json!([text("b")]))] });
        let doc = document(json!([quote]), json!({}));
        let formula = formulas(&doc)[0];
        assert_eq!(texts(&doc)[0].y, formula.rect.bottom() + 16.0);
    }

    #[test]
    fn a_display_formula_in_a_cell_is_a_part_of_it() {
        let cell =
            json!({ "type": "TableCell", "children": [text("one "), display("a"), text(" two")] });
        let row = json!({ "type": "TableRow", "children": [cell] });
        let body = json!({ "type": "TableBody", "children": [row] });
        let doc = document(json!([{ "type": "Table", "children": [body] }]), json!({}));
        let table = doc.items.iter().find_map(|item| match item {
            LaidOutItem::Table(table) => Some(table),
            _ => None,
        });
        let parts = &table.expect("a table").cells[0].parts;
        let [CellPart::Text { y: above, text, .. }, CellPart::Formula(formula), CellPart::Text { y: below, .. }] =
            &parts[..]
        else {
            panic!("three parts");
        };
        assert_eq!(formula.rect.y, above + text.height);
        assert_eq!(*below, formula.rect.bottom() + 16.0);
    }
}
