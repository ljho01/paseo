//! The text of one Markdown view as a part of the window's selection.
//!
//! The view paints each paragraph, code block and table cell as its own run of
//! shaped text, so there is no single string to select in. This module treats
//! them as one document read top to bottom: a position is a block and a byte
//! offset in it. The window owns the selection and asks which place a point is
//! at, what to copy and what to highlight.
//!
//! A pointer above the first block is at the start, one below the last at the
//! end, and one between blocks in the nearest one.
//!
//! Inline images are atoms: one character of the text, which copies as its source.
//! A formula is one for each part that a line may end after, and any of them copies
//! as the source of all.

use crate::copy::{copy_selected, selected_range};
use crate::document_cache::Document;
use crate::inline::{InlineLayout, Rect};
use crate::layout::{CellPart, LaidOutDocument, LaidOutItem};
use react_native_gpui::extensions::selection::{
    CopiedText, SelectableText, SelectedText, TextPosition,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

/// Where a block of text sits in the laid out document, which is how the
/// renderer finds the highlight that belongs to what it is painting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockSource {
    /// A paragraph, heading, admonition title, displayed formula or the code of a
    /// code block: the item at this index.
    Item(usize),
    TableCell {
        item: usize,
        cell: usize,
        part: usize,
    },
}

/// The highlights of one selection, by the block they belong to.
#[derive(Default)]
pub struct Highlights(HashMap<BlockSource, Vec<Rect>>);

impl Highlights {
    pub fn rects(&self, source: BlockSource) -> &[Rect] {
        self.0.get(&source).map_or(&[], Vec::as_slice)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What is highlighted of the selected part of a document.
pub(crate) fn highlights(doc: &LaidOutDocument, selected: SelectedText) -> Highlights {
    let blocks = text_blocks(doc);
    let mut highlights = HashMap::new();
    let first = selected.start.map_or(0, |start| start.block);
    // One that ends ahead of a block ends after the one before.
    let last = selected.end.map_or(usize::MAX, |end| match end.offset {
        0 => end.block.saturating_sub(1),
        _ => end.block.min(blocks.len().saturating_sub(1)),
    });
    for (index, block) in blocks.iter().enumerate() {
        let Some(text) = block.text.filter(|_| (first..=last).contains(&index)) else {
            continue;
        };
        let range = selected_range(selected, index, block.text());
        let rects = text.selection_rects(range, index < last);
        if !rects.is_empty() {
            highlights.insert(block.source, rects);
        }
    }
    highlights.extend(selected_drawings(doc, selected));
    Highlights(highlights)
}

/// The highlights of what is drawn between the blocks of text: of the texts in a formula,
/// and of all of a picture or a video.
fn selected_drawings(
    doc: &LaidOutDocument,
    selected: SelectedText,
) -> impl Iterator<Item = (BlockSource, Vec<Rect>)> + '_ {
    // How many of the gaps so far are in the last item.
    let (mut last, mut count) = (None, 0);
    doc.leaves.iter().filter_map(move |leaf| {
        let item = leaf.item?;
        count = if last == Some(item) { count + 1 } else { 0 };
        last = Some(item);
        if !leaf.is_selected_gap(selected) {
            return None;
        }
        let source = BlockSource::Item(item);
        match doc.items.get(item)? {
            LaidOutItem::Formula(formula) => Some((source, formula.highlights())),
            LaidOutItem::Picture(picture) => Some((source, vec![picture.rect])),
            LaidOutItem::Video(video) => Some((source, vec![video.rect])),
            LaidOutItem::Table(table) => {
                let parts = table.cells.iter().enumerate().flat_map(|(cell, laid_out)| {
                    let parts = laid_out.parts.iter().enumerate();
                    parts.map(move |(part, laid_out)| (cell, part, laid_out))
                });
                let is_drawn = |part: &CellPart| !matches!(part, CellPart::Text { .. });
                let mut drawn = parts.filter(|(_, _, laid_out)| is_drawn(laid_out));
                let (cell, part, laid_out) = drawn.nth(count)?;
                let rects = match laid_out {
                    CellPart::Formula(formula) => formula.highlights(),
                    CellPart::Picture(picture) => vec![picture.rect],
                    CellPart::Text { .. } => return None,
                };
                Some((BlockSource::TableCell { item, cell, part }, rects))
            }
            _ => None,
        }
    })
}

/// The text of a view, which the window's selection runs through.
pub(crate) struct DocumentText {
    pub(crate) document: Arc<Document>,
    pub(crate) layout: Arc<LaidOutDocument>,
    /// How far each table and code block is scrolled sideways.
    pub(crate) scrolled: HashMap<usize, f32>,
}

impl SelectableText for DocumentText {
    fn block_count(&self) -> usize {
        text_blocks(&self.layout).len()
    }

    fn block_text(&self, block: usize) -> Cow<'_, str> {
        let block = text_blocks(&self.layout).into_iter().nth(block);
        let text = block.and_then(|block| block.text);
        Cow::Borrowed(text.map_or("", |layout| layout.text.text.as_str()))
    }

    fn position_at(&self, point: (f32, f32)) -> TextPosition {
        let scroll_x = |item| self.scrolled.get(&item).copied().unwrap_or(0.0);
        locate(&text_blocks(&self.layout), point, &scroll_x).unwrap_or_default()
    }

    fn range_rects(
        &self,
        block: usize,
        range: std::ops::Range<usize>,
    ) -> Vec<(f32, f32, f32, f32)> {
        let blocks = text_blocks(&self.layout);
        let Some(b) = blocks.get(block) else {
            return Vec::new();
        };
        let Some(text) = b.text else {
            return Vec::new();
        };
        let scroll = b
            .text_scroll
            .and_then(|item| self.scrolled.get(&item))
            .copied()
            .unwrap_or_default();
        text.font_rects(range)
            .into_iter()
            .map(|r| {
                (
                    r.x + b.origin.0 - scroll,
                    r.y + b.origin.1,
                    r.width,
                    r.height,
                )
            })
            .collect()
    }

    fn copy(&self, selected: SelectedText) -> CopiedText {
        CopiedText {
            plain: visible_text(&self.layout, selected),
            ..copy_selected(self.document.snapshot(), &self.layout, selected, false)
        }
    }

    fn copy_source(&self, selected: SelectedText, is_all: bool) -> Option<CopiedText> {
        self.source_group()?;
        let snapshot = self.document.snapshot();
        Some(copy_selected(snapshot, &self.layout, selected, is_all))
    }

    fn source_group(&self) -> Option<&str> {
        self.document.source_group()
    }

    fn blank_lines(&self) -> (usize, usize) {
        let blocks = self.block_count();
        let count = |at| {
            self.layout
                .blank_lines
                .iter()
                .filter(|line| **line == at)
                .count()
        };
        (count(0), count(blocks))
    }
}

/// The selected text as a browser copies it: blocks on lines of their own, the
/// cells of a row between tabs, and nothing for a picture.
pub(crate) fn visible_text(doc: &LaidOutDocument, selected: SelectedText) -> String {
    let blocks = text_blocks(doc);
    let mut out = String::new();
    let mut previous: Option<usize> = None;
    let first = selected.start.map_or(0, |start| start.block);
    let last = selected.end.map_or(usize::MAX, |end| end.block);
    for (index, block) in blocks.iter().enumerate() {
        if !(first..=last).contains(&index) {
            continue;
        }
        let range = selected_range(selected, index, block.text());
        // A selection that only touches the end of its first block or the start
        // of its last takes nothing from it. A cell keeps its column.
        let is_edge = selected.start.is_some_and(|start| start.block == index)
            || selected.end.is_some_and(|end| end.block == index);
        let is_cell = matches!(block.source, BlockSource::TableCell { .. });
        if is_edge && range.is_empty() && !is_cell {
            continue;
        }
        if let Some(previous) = previous {
            let lines = doc
                .blank_lines
                .iter()
                .filter(|line| (previous + 1..=index).contains(line));
            out.push_str(match block.join {
                Join::Newline => "\n",
                Join::Tab => "\t",
            });
            out.extend(lines.map(|_| '\n'));
        }
        previous = Some(index);
        let text = block
            .text
            .map_or_else(String::new, |layout| layout.text.visible(range));
        out.push_str(&text);
    }
    out
}

/// Where in the document a pointer at `point` is. Above or below the whole
/// document it is the start or end of it. Otherwise it is in the block under the
/// pointer, or the nearest one, and above or below that block's text the start
/// or end of the block.
fn locate(
    blocks: &[TextBlock<'_>],
    point: (f32, f32),
    scroll_x: &dyn Fn(usize) -> f32,
) -> Option<TextPosition> {
    let last = blocks.last()?;
    // Decided before the nearest box: under a table's first column the nearest
    // cell is not the one that ends the document.
    let top = blocks.iter().map(|b| b.hit.y).fold(f32::INFINITY, f32::min);
    let bottom = blocks
        .iter()
        .map(|b| b.hit.y + b.hit.height)
        .fold(f32::NEG_INFINITY, f32::max);
    if point.1 < top {
        return Some(TextPosition {
            block: 0,
            offset: 0,
        });
    }
    if point.1 >= bottom {
        return Some(TextPosition {
            block: blocks.len() - 1,
            offset: last.len(),
        });
    }
    let (index, block) = blocks
        .iter()
        .enumerate()
        .map(|(index, block)| (index, block, block.distance_to(point, scroll_x)))
        .fold(
            None::<(usize, &TextBlock<'_>, f32)>,
            |best, candidate| match best {
                Some(best) if best.2 <= candidate.2 => Some(best),
                _ => Some(candidate),
            },
        )
        .map(|(index, block, _)| (index, block))?;
    let scrolled = block.text_scroll.map_or(0.0, scroll_x);
    let x = point.0 - block.origin.0 + scrolled;
    let y = point.1 - block.origin.1;
    let offset = match block.text {
        Some(text) if y >= text.height => text.len(),
        Some(text) if y >= 0.0 => text.index_at(x, y),
        _ => 0,
    };
    Some(TextPosition {
        block: index,
        offset,
    })
}

impl TextBlock<'_> {
    fn text(&self) -> &str {
        self.text.map_or("", |layout| layout.text.text.as_str())
    }

    fn len(&self) -> usize {
        self.text().len()
    }

    /// How far `point` is from the block's box, with a table's scroll applied.
    fn distance_to(&self, point: (f32, f32), scroll_x: &dyn Fn(usize) -> f32) -> f32 {
        let x = point.0 + self.box_scroll.map_or(0.0, scroll_x);
        let outside =
            |value: f32, from: f32, size: f32| (from - value).max(value - (from + size)).max(0.0);
        let dx = outside(x, self.hit.x, self.hit.width);
        let dy = outside(point.1, self.hit.y, self.hit.height);
        dx * dx + dy * dy
    }
}

/// How a block joins the one before it in copied text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Join {
    Newline,
    Tab,
}

/// A run of text a reader can select, with where it is.
pub(crate) struct TextBlock<'a> {
    pub(crate) source: BlockSource,
    /// `None` for a cell without text, which still holds its column.
    pub(crate) text: Option<&'a InlineLayout>,
    /// What a press lands in: the text's box, a code block's card, a cell.
    hit: Rect,
    /// Where the text starts, in the document.
    pub(crate) origin: (f32, f32),
    /// The scroller whose offset moves the hit box.
    box_scroll: Option<usize>,
    /// The scroller whose offset moves the text.
    pub(crate) text_scroll: Option<usize>,
    join: Join,
}

pub(crate) fn text_blocks<'a>(doc: &'a LaidOutDocument) -> Vec<TextBlock<'a>> {
    let mut blocks = Vec::new();
    for (item, laid_out) in doc.items.iter().enumerate() {
        match laid_out {
            LaidOutItem::Text(text) if text.selectable => {
                let (x, width) = text.line.unwrap_or((text.x, text.text.width));
                blocks.push(TextBlock {
                    source: BlockSource::Item(item),
                    text: Some(&text.text),
                    hit: Rect {
                        x,
                        y: text.y,
                        width,
                        height: text.text.height,
                    },
                    origin: (text.x, text.y),
                    box_scroll: None,
                    text_scroll: None,
                    join: Join::Newline,
                });
            }
            LaidOutItem::Code(code) => blocks.push(TextBlock {
                source: BlockSource::Item(item),
                text: Some(&code.text),
                hit: code.frame.rect,
                origin: (code.x, code.y),
                box_scroll: None,
                text_scroll: code.scrolls().then_some(item),
                join: Join::Newline,
            }),
            LaidOutItem::Table(table) => {
                let scroll = table.scrolls().then_some(item);
                for (cell, laid_out) in table.cells.iter().enumerate() {
                    let hit = laid_out.rect.moved(table.rect.x, table.rect.y);
                    let mut join = if laid_out.starts_row {
                        Join::Newline
                    } else {
                        Join::Tab
                    };
                    let mut push = |part, text: Option<&'a InlineLayout>, origin, hit| {
                        blocks.push(TextBlock {
                            source: BlockSource::TableCell { item, cell, part },
                            text,
                            hit,
                            origin,
                            box_scroll: scroll,
                            text_scroll: scroll,
                            join: std::mem::replace(&mut join, Join::Newline),
                        });
                    };
                    let parts = laid_out.parts.iter().enumerate();
                    let mut texts = parts
                        .filter_map(|(part, laid_out)| match laid_out {
                            CellPart::Text { x, y, text } => {
                                Some((part, text, (table.rect.x + x, table.rect.y + y)))
                            }
                            _ => None,
                        })
                        .peekable();
                    if texts.peek().is_none() {
                        push(0, None, (hit.x, hit.y), hit);
                    }
                    // A text has the cell down to the next one.
                    let mut y = hit.y;
                    while let Some((part, text, origin)) = texts.next() {
                        let bottom = texts.peek().map_or(hit.bottom(), |(.., next)| next.1);
                        let height = bottom - y;
                        push(part, Some(&**text), origin, Rect { y, height, ..hit });
                        y = bottom;
                    }
                }
            }
            _ => {}
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::layout_document;
    use crate::model::MarkdownSnapshot;
    use serde_json::{json, Value};

    /// Without fonts every character is half its size wide, so a column and a
    /// line name a character exactly.
    const CELL_W: f32 = 10.0;
    const LINE_H: f32 = 20.0;

    fn snapshot(children: Value) -> MarkdownSnapshot {
        let mut snapshot: MarkdownSnapshot = serde_json::from_value(json!({
            "ast": { "type": "Document", "children": children },
            "style": {
                "paragraph": { "fontSize": CELL_W * 2.0, "lineHeight": LINE_H },
                "h1": { "fontSize": CELL_W * 2.0, "lineHeight": LINE_H },
                "list": { "fontSize": CELL_W * 2.0, "lineHeight": LINE_H },
                "codeBlock": { "fontSize": CELL_W * 2.0, "lineHeight": LINE_H },
                "table": { "fontSize": CELL_W * 2.0, "lineHeight": LINE_H },
            },
        }))
        .expect("snapshot");
        snapshot.content_hash = 1;
        snapshot.selectable = true;
        snapshot
    }

    fn text(content: &str) -> Value {
        json!({ "type": "Text", "content": content })
    }

    fn paragraph(content: &str) -> Value {
        json!({ "type": "Paragraph", "children": [text(content)] })
    }

    fn text_in(children: Value, width: f32) -> DocumentText {
        let document = Arc::new(Document::new(snapshot(children)));
        DocumentText {
            layout: document.layout(Some(width), 0.0),
            document,
            scrolled: HashMap::new(),
        }
    }

    fn text_of(children: Value) -> DocumentText {
        text_in(children, 600.0)
    }

    /// Where each run of text starts, read off the layout and not off the
    /// selection's own view of it, so a wrong origin there misses the text.
    fn text_origins(doc: &LaidOutDocument) -> Vec<(f32, f32)> {
        doc.items
            .iter()
            .flat_map(|item| match item {
                LaidOutItem::Text(text) => vec![(text.x, text.y)],
                LaidOutItem::Code(code) => vec![(code.x, code.y)],
                LaidOutItem::Table(table) => table
                    .cells
                    .iter()
                    .flat_map(|cell| &cell.parts)
                    .filter_map(|part| match part {
                        CellPart::Text { x, y, .. } => Some((table.rect.x + x, table.rect.y + y)),
                        CellPart::Picture(_) | CellPart::Formula(_) => None,
                    })
                    .collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    /// The point over `column` of `line` in block `block`.
    fn point(text: &DocumentText, block: usize, line: usize, column: usize) -> (f32, f32) {
        let (x, y) = text_origins(&text.layout)[block];
        (
            x + column as f32 * CELL_W,
            y + line as f32 * LINE_H + LINE_H / 2.0,
        )
    }

    /// The part between two points.
    fn between(text: &DocumentText, from: (f32, f32), to: (f32, f32)) -> SelectedText {
        let (from, to) = (text.position_at(from), text.position_at(to));
        SelectedText {
            start: Some(from.min(to)),
            end: Some(from.max(to)),
        }
    }

    fn selected(text: &DocumentText, from: (f32, f32), to: (f32, f32)) -> String {
        text.copy(between(text, from, to)).plain
    }

    const ALL: SelectedText = SelectedText {
        start: None,
        end: None,
    };

    #[test]
    fn two_points_in_a_paragraph_select_the_characters_between_them() {
        let text = text_of(json!([paragraph("Hello brave world")]));
        let (from, to) = (point(&text, 0, 0, 6), point(&text, 0, 0, 11));
        assert_eq!(selected(&text, from, to), "brave");
        assert_eq!(selected(&text, to, from), "brave");
    }

    fn mixed_document() -> DocumentText {
        text_of(json!([
            { "type": "Heading", "attributes": { "level": "1" }, "children": [text("Title")] },
            paragraph("First paragraph"),
            { "type": "UnorderedList", "children": [
                { "type": "ListItem", "children": [paragraph("one")] },
                { "type": "ListItem", "children": [paragraph("two")] },
            ] },
            { "type": "CodeBlock", "content": "let a = 1;\nlet b = 2;", "attributes": { "language": "rust" } },
            { "type": "Blockquote", "children": [paragraph("Quoted")] },
            { "type": "Table", "children": [
                { "type": "TableHead", "children": [
                    { "type": "TableRow", "children": [
                        { "type": "TableCell", "children": [text("Name")] },
                        { "type": "TableCell", "children": [text("Role")] },
                    ] },
                ] },
                { "type": "TableBody", "children": [
                    { "type": "TableRow", "children": [
                        { "type": "TableCell", "children": [text("Ada")] },
                        { "type": "TableCell", "children": [text("Maths")] },
                    ] },
                ] },
            ] },
        ]))
    }

    #[test]
    fn every_kind_of_block_copies_in_reading_order() {
        let text = mixed_document();
        let last = text.block_count() - 1;
        let (from, to) = (point(&text, 0, 0, 0), point(&text, last, 0, 5));
        // Code and quotes are apart from what is next to them, as in a browser.
        assert_eq!(
            selected(&text, from, to),
            "Title\nFirst paragraph\none\ntwo\nlet a = 1;\nlet b = 2;\n\n\nQuoted\nName\tRole\nAda\tMaths"
        );
    }

    #[test]
    fn a_selection_that_starts_and_ends_mid_block_keeps_only_the_covered_text() {
        let text = mixed_document();
        // From "paragraph" in the second block to "let" in the code.
        let code = (0..text.block_count())
            .find(|&block| text.block_text(block).starts_with("let a"))
            .expect("code block");
        let (from, to) = (point(&text, 1, 0, 6), point(&text, code, 0, 3));
        assert_eq!(selected(&text, from, to), "paragraph\none\ntwo\nlet");
    }

    #[test]
    fn below_the_last_block_is_its_end() {
        let text = text_of(json!([paragraph("alpha"), paragraph("omega")]));
        let below = (3.0, text.layout.height + 200.0);
        assert_eq!(selected(&text, point(&text, 0, 0, 2), below), "pha\nomega");
    }

    #[test]
    fn below_a_table_is_after_its_last_row_under_any_column() {
        let text = mixed_document();
        let below = (3.0, text.layout.height + 50.0);
        let copied = selected(&text, point(&text, 0, 0, 0), below);
        assert!(copied.ends_with("Name\tRole\nAda\tMaths"), "{copied:?}");
    }

    #[test]
    fn above_a_table_is_ahead_of_its_first_row_over_any_column() {
        let text = text_of(json!([{ "type": "Table", "children": [
            { "type": "TableBody", "children": [
                { "type": "TableRow", "children": [
                    { "type": "TableCell", "children": [text("Ada")] },
                    { "type": "TableCell", "children": [text("Maths")] },
                ] },
            ] },
        ] }]));
        let above = (point(&text, 1, 0, 1).0, -50.0);
        assert_eq!(selected(&text, point(&text, 1, 0, 5), above), "Ada\tMaths");
    }

    #[test]
    fn above_the_first_block_is_its_start() {
        let text = text_of(json!([paragraph("alpha"), paragraph("omega")]));
        assert_eq!(
            selected(&text, point(&text, 1, 0, 3), (3.0, -50.0)),
            "alpha\nome"
        );
    }

    #[test]
    fn past_the_end_of_a_line_is_the_end_of_that_line() {
        let text = text_of(json!([paragraph("alpha beta")]));
        let past = (900.0, point(&text, 0, 0, 0).1);
        assert_eq!(selected(&text, point(&text, 0, 0, 6), past), "beta");
    }

    #[test]
    fn any_part_of_a_formula_copies_all_of_it() {
        let formula = json!({ "type": "LatexMathInline", "children": [text("a=b")] });
        let children = json!([text("x "), formula, text(" y")]);
        let text = text_of(json!([{ "type": "Paragraph", "children": children }]));
        let from = |offset| SelectedText {
            start: Some(TextPosition { block: 0, offset }),
            end: None,
        };
        let second = "x ".len() + '\u{FFFC}'.len_utf8();
        assert_eq!(text.copy(ALL).plain, "x $a=b$ y");
        assert_eq!(text.copy(from(second)).plain, "$a=b$ y");
        let source = copy_selected(text.document.snapshot(), &text.layout, from(second), false);
        assert_eq!(source.plain, "$a=b$ y");
    }

    #[test]
    fn a_blank_cell_at_either_end_of_a_selection_keeps_its_column() {
        let row = |first: &str, second: &str| {
            json!({ "type": "TableRow", "children": [
                { "type": "TableCell", "children": [text(first)] },
                { "type": "TableCell", "children": [text(second)] },
            ]})
        };
        let text = text_of(json!([{ "type": "Table", "children": [
            { "type": "TableHead", "children": [row("", "Role")] },
            { "type": "TableBody", "children": [row("Ada", "")] },
        ]}]));
        assert_eq!(text.copy(ALL).plain, "\tRole\nAda\t");
    }

    #[test]
    fn a_position_holds_in_another_width() {
        let paragraphs = json!([paragraph("Hello brave world")]);
        let narrow = text_in(paragraphs.clone(), 300.0);
        let part = between(&narrow, point(&narrow, 0, 0, 6), point(&narrow, 0, 0, 11));
        let wide = text_in(paragraphs, 500.0);
        assert_eq!(wide.copy(part).plain, "brave");
    }

    #[test]
    fn highlights_cover_only_the_selected_blocks() {
        let text = text_of(json!([
            paragraph("alpha"),
            paragraph("beta"),
            paragraph("gamma")
        ]));
        let part = between(&text, point(&text, 0, 0, 2), point(&text, 1, 0, 2));
        let highlights = highlights(&text.layout, part);
        let blocks = text_blocks(&text.layout);
        // A space wider where the selection goes on in the next block.
        assert_eq!(
            highlights.rects(blocks[0].source),
            [Rect {
                x: 20.0,
                y: 0.0,
                width: 40.0,
                height: LINE_H
            }]
        );
        assert_eq!(
            highlights.rects(blocks[1].source),
            [Rect {
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: LINE_H
            }]
        );
        assert!(highlights.rects(blocks[2].source).is_empty());
    }

    #[test]
    fn a_picture_is_selected_with_the_text_on_both_sides_of_it() {
        let image = || json!({ "type": "Image", "attributes": { "url": "https://a.b/c.png" } });
        let cell = json!({ "type": "TableCell", "children": [text("one "), image(), text("t")] });
        let row = json!({ "type": "TableRow", "children": [cell] });
        let body = json!({ "type": "TableBody", "children": [row] });
        let text = text_of(json!([
            paragraph("alpha"),
            image(),
            paragraph("beta"),
            { "type": "Table", "children": [body] },
        ]));
        let at = |is_it: fn(&LaidOutItem) -> bool| text.layout.items.iter().position(is_it);
        let picture = at(|item| matches!(item, LaidOutItem::Picture(_))).unwrap();
        let table = at(|item| matches!(item, LaidOutItem::Table(_))).unwrap();
        let in_cell = BlockSource::TableCell {
            item: table,
            cell: 0,
            part: 1,
        };
        let picture = BlockSource::Item(picture);
        let is_tinted = |source, start: (usize, usize), end: (usize, usize)| {
            let place = |(block, offset)| Some(TextPosition { block, offset });
            let selected = SelectedText {
                start: place(start),
                end: place(end),
            };
            !highlights(&text.layout, selected).rects(source).is_empty()
        };

        assert!(is_tinted(picture, (0, 2), (1, 1)));
        assert!(!is_tinted(picture, (0, 2), (0, 5)));
        assert!(!is_tinted(picture, (1, 0), (1, 4)));
        assert!(is_tinted(in_cell, (2, 0), (3, 1)));
        assert!(!is_tinted(in_cell, (0, 0), (2, 2)));
    }

    #[test]
    fn formulas_are_highlighted_text_by_text() {
        let formula = |kind: &str, source| json!({ "type": kind, "children": [text(source)] });
        let table = |formula: Value| {
            let cell =
                json!({ "type": "TableCell", "children": [text("one "), formula, text("t")] });
            let row = json!({ "type": "TableRow", "children": [cell] });
            let body = json!({ "type": "TableBody", "children": [row] });
            json!({ "type": "Table", "children": [body] })
        };
        let inline = json!([text("x "), formula("LatexMathInline", "a+b"), text(" y")]);
        let text = text_of(json!([
            { "type": "Paragraph", "children": inline },
            formula("LatexMathDisplay", "a+b"),
            table(formula("LatexMathDisplay", "a+b")),
            paragraph("end"),
        ]));
        let is_formula = |item: &LaidOutItem| matches!(item, LaidOutItem::Formula(_));
        let is_table = |item: &LaidOutItem| matches!(item, LaidOutItem::Table(_));
        let displayed = text.layout.items.iter().position(is_formula).unwrap();
        let displayed = BlockSource::Item(displayed);
        let in_cell = BlockSource::TableCell {
            item: text.layout.items.iter().position(is_table).unwrap(),
            cell: 0,
            part: 1,
        };

        let all = highlights(&text.layout, ALL);
        // Between the two texts, `a`, `+` and `b` with gaps between them.
        assert_eq!(all.rects(BlockSource::Item(0)).len(), 5);
        for source in [displayed, in_cell] {
            let rects = all.rects(source);
            assert_eq!(rects.len(), 3);
            assert!(rects.windows(2).all(|two| two[0].right() < two[1].x));
            assert!(rects.windows(2).all(|two| two[0].height == two[1].height));
        }

        let first = SelectedText {
            start: None,
            end: Some(TextPosition {
                block: 0,
                offset: 1,
            }),
        };
        let first = highlights(&text.layout, first);
        assert_eq!(first.rects(BlockSource::Item(0)).len(), 1);
        assert!(first.rects(displayed).is_empty());
        assert!(first.rects(in_cell).is_empty());
    }

    #[test]
    fn a_selection_that_only_touches_a_block_does_not_go_on_to_it() {
        let text = text_of(json!([paragraph("alpha"), paragraph("beta")]));
        let blocks = text_blocks(&text.layout);
        let widths = |start: (usize, usize), end: (usize, usize)| -> Vec<f32> {
            let place = |(block, offset)| Some(TextPosition { block, offset });
            let part = SelectedText {
                start: place(start),
                end: place(end),
            };
            let highlights = highlights(&text.layout, part);
            blocks
                .iter()
                .flat_map(|block| highlights.rects(block.source))
                .map(|rect| rect.width)
                .collect()
        };
        assert_eq!(widths((0, 2), (1, 0)), [30.0]);
        assert_eq!(widths((0, 5), (1, 2)), [20.0]);
    }

    #[test]
    fn the_padding_of_a_chip_is_not_highlighted() {
        let mut snapshot = json!({ "ast": { "type": "Document", "children": [
            { "type": "Paragraph", "children": [
                text("a "),
                { "type": "Code", "children": [text("bc")] },
                text(" d"),
            ] },
        ] } });
        snapshot["style"] = json!({ "code": { "borderWidth": 1.0 } });
        let snapshot: MarkdownSnapshot = serde_json::from_value(snapshot).unwrap();
        let layout = layout_document(&snapshot, Some(500.0), 0.0);
        let highlights = highlights(&layout, ALL);
        let rects = highlights.rects(BlockSource::Item(0));
        assert_eq!(rects.len(), 3, "{rects:?}");
        assert!(rects[0].right() < rects[1].x && rects[1].right() < rects[2].x);
    }

    #[test]
    fn each_text_of_a_cell_is_found_under_the_pointer() {
        let image = json!({ "type": "Image", "attributes": { "url": "https://a.b/c.png" } });
        let cell =
            json!({ "type": "TableCell", "children": [text("above"), image, text("below")] });
        let row = json!({ "type": "TableRow", "children": [cell] });
        let body = json!({ "type": "TableBody", "children": [row] });
        let text = text_of(json!([{ "type": "Table", "children": [body] }]));
        let blocks = text_blocks(&text.layout);
        assert_eq!(blocks.len(), 2);
        for (block, found) in blocks.iter().enumerate() {
            let at = |x: f32, y: f32| text.position_at((found.origin.0 + x, found.origin.1 + y));
            assert_eq!(at(21.0, 10.0), TextPosition { block, offset: 2 });
        }
        let on_picture = (blocks[0].origin.0, blocks[1].origin.1 - 1.0);
        assert_eq!(
            text.position_at(on_picture),
            TextPosition {
                block: 0,
                offset: 5
            }
        );
    }

    #[test]
    fn neither_a_box_to_tick_nor_the_end_of_a_picture_is_highlighted() {
        let image = json!({ "type": "Image", "attributes": { "url": "https://a.b/c.png" } });
        let line = |content| json!({ "type": "Paragraph", "children": content });
        let task = json!({ "type": "ListItem",
            "attributes": { "isTask": "true" },
            "children": [line(json!([text("ab")]))] });
        let text = text_of(json!([
            line(json!([text("ab "), image])),
            { "type": "UnorderedList", "children": [task] },
            paragraph("end"),
        ]));
        let blocks = text_blocks(&text.layout);
        let highlights = highlights(&text.layout, ALL);
        let spans = |block: usize| -> Vec<(f32, f32)> {
            let rects = highlights.rects(blocks[block].source).iter();
            rects.map(|rect| (rect.x, rect.right())).collect()
        };

        let picture = blocks[0].text.unwrap().atoms().next().unwrap().1;
        assert_eq!(spans(0), [(0.0, picture.right())]);
        let ticked = blocks[1].text.unwrap().atoms().next().unwrap().1;
        assert_eq!(spans(1), [(ticked.right(), ticked.right() + 30.0)]);
    }

    #[test]
    fn a_line_break_in_code_is_highlighted_as_a_space() {
        let text = text_of(json!([{ "type": "CodeBlock", "content": "ab\n\ncd" }]));
        let part = SelectedText {
            start: Some(TextPosition {
                block: 0,
                offset: 1,
            }),
            end: Some(TextPosition {
                block: 0,
                offset: 5,
            }),
        };
        let highlights = highlights(&text.layout, part);
        let widths: Vec<(f32, f32)> = highlights
            .rects(BlockSource::Item(0))
            .iter()
            .map(|rect| (rect.x, rect.width))
            .collect();
        assert_eq!(widths, [(10.0, 20.0), (0.0, 10.0), (0.0, 10.0)]);
    }

    #[test]
    fn a_collapsed_selection_paints_nothing() {
        let text = text_of(json!([paragraph("alpha")]));
        let at = point(&text, 0, 0, 2);
        assert!(highlights(&text.layout, between(&text, at, at)).is_empty());
    }

    #[test]
    fn a_browser_copies_nothing_for_an_inline_image_and_markdown_its_source() {
        let url = "data:image/png;base64,iVBORw0KGgo=";
        let children = json!([
            text("see "),
            { "type": "Image", "attributes": { "url": url, "alt": "badge" } },
            text(" here"),
        ]);
        // In a heading the picture is a block of its own.
        for (node, visible, mark) in [
            (json!({ "type": "Paragraph" }), "see  here", ""),
            (
                json!({ "type": "Heading", "attributes": { "level": "4" } }),
                "see\nhere",
                "#### ",
            ),
        ] {
            let mut node = node;
            node["children"] = children.clone();
            let text = text_of(json!([node]));
            assert_eq!(text.copy(ALL).plain, visible);
            let snapshot = text.document.snapshot();
            assert_eq!(
                copy_selected(snapshot, &text.layout, ALL, true).plain,
                format!("{mark}see ![badge]({url}) here")
            );
        }
    }

    #[test]
    fn list_numbers_are_not_part_of_the_text() {
        let text = text_of(json!([{ "type": "OrderedList", "children": [
            { "type": "ListItem", "children": [paragraph("one")] },
            { "type": "ListItem", "children": [paragraph("two")] },
        ] }]));
        assert_eq!(text.copy(ALL).plain, "one\ntwo");
    }

    #[test]
    fn a_scrolled_table_maps_the_pointer_to_the_cell_underneath() {
        let cell = |content: &str| json!({ "type": "TableCell", "children": [text(content)] });
        let table = json!([{ "type": "Table", "children": [{ "type": "TableBody", "children": [
            { "type": "TableRow", "children": [cell("first"), cell("second"), cell("third")] },
        ] }] }]);
        let mut text = text_in(table, 60.0);
        text.scrolled.insert(0, 120.0);
        let at = text.position_at((50.0, 10.0));
        assert_eq!(text.block_text(at.block), "third");
    }

    #[test]
    fn a_point_beside_an_admonition_title_is_in_the_title() {
        let text = text_of(json!([{
            "type": "Admonition",
            "attributes": { "admonitionType": "warning" },
            "children": [paragraph("a much longer line of text")],
        }]));
        let (x, y) = text_origins(&text.layout)[0];
        let title = |offset| TextPosition { block: 0, offset };
        // Past the end of the line, just above it, and on the icon.
        assert_eq!(text.position_at((x + 300.0, y + 5.0)), title(7));
        assert_eq!(text.position_at((x + 300.0, y - 1.0)), title(0));
        assert_eq!(text.position_at((x - 15.0, y + 5.0)), title(0));
    }
}
