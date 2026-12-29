//! The document as the parts a reader gets to one by one: what assistive technology
//! reads and what Tab stops at.
//!
//! The roles, names and order are those a browser gives the page of the web
//! renderers in `src/web`. A link, picture, task or control keeps its id while the
//! document grows, so the focus stays on it through a streamed answer.

use crate::builder::{image_label, image_title};
use crate::copy::address;
use crate::inline::{AtomKind, InlineLayout, Rect};
use crate::interaction::PressTarget;
use crate::layout::{
    checkbox_box, holds_only_images, is_block, is_task, CellPart, ControlBlockKind,
    LaidOutDocument, LaidOutItem, LaidOutPicture,
};
use crate::model::{AstNode, BlockControls, MarkdownSnapshot};
use crate::selection::{text_blocks, TextBlock};
use gpui::Role;
use react_native_gpui::extensions::{Part, PartFocus, PartsWanted, RectF};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// How far ahead of its line a list marker is looked for.
const MARKER_ROOM: f32 = 24.0;

/// A part that does something, by its index among those of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Link(u32),
    Image(u32),
    Task(u32),
    /// The control in the corner of a code block or quote.
    Block(u32),
}

impl Stop {
    pub(crate) fn id(self) -> u64 {
        let (kind, index) = match self {
            Self::Link(index) => (1, index),
            Self::Image(index) => (2, index),
            Self::Task(index) => (3, index),
            Self::Block(index) => (4, index),
        };
        kind << 32 | u64::from(index)
    }

    pub(crate) fn from_id(id: u64) -> Option<Self> {
        let index = id as u32;
        match id >> 32 {
            1 => Some(Self::Link(index)),
            2 => Some(Self::Image(index)),
            3 => Some(Self::Task(index)),
            4 => Some(Self::Block(index)),
            _ => None,
        }
    }
}

/// The ids of the parts that are only read start here.
const READ_IDS: u64 = 5 << 32;

#[derive(Default)]
pub(crate) struct DocumentParts {
    pub parts: Arc<[Part]>,
    /// What a press on each picture does.
    pub images: Vec<PressTarget>,
}

/// The parts of a document. `scroll_x` is how far each table is scrolled.
pub(crate) fn document_parts(
    snapshot: &MarkdownSnapshot,
    doc: &LaidOutDocument,
    scroll_x: &dyn Fn(usize) -> f32,
    wanted: PartsWanted,
) -> DocumentParts {
    let is_read = wanted == PartsWanted::All;
    let controls = snapshot.desktop.block_controls.as_ref();
    if !is_read && !has_stops(doc, controls) {
        return DocumentParts::default();
    }
    let leaves = doc.leaves.iter().enumerate();
    let links = doc.links.iter().enumerate();
    let mut walk = Walk {
        doc,
        controls,
        scroll_x,
        is_read,
        texts: text_blocks(doc),
        leaves: leaves.map(|(index, leaf)| (leaf.node, index)).collect(),
        links: links
            .map(|(index, link)| (link.node, index as u32))
            .collect(),
        images: Vec::new(),
        tasks: 0,
        blocks: 0,
        reads: 0,
        pictures_of_cell: Vec::new(),
        formulas_of_cell: Vec::new(),
        is_in_link: false,
    };
    DocumentParts {
        parts: walk.blocks(snapshot.ast.children_slice(), 0).into(),
        images: walk.images,
    }
}

/// Whether anything in the document can have the focus.
fn has_stops(doc: &LaidOutDocument, controls: Option<&BlockControls>) -> bool {
    let has_picture = |text: &InlineLayout| {
        let mut atoms = text.text.atoms.iter();
        atoms.any(|atom| matches!(atom.kind, AtomKind::Image { pressable, .. } if pressable))
    };
    !doc.links.is_empty()
        || !doc.tasks.is_empty()
        || controls.is_some() && !doc.blocks.is_empty()
        || doc.items.iter().any(|item| match item {
            LaidOutItem::Picture(picture) => picture.pressable,
            LaidOutItem::Text(text) => has_picture(&text.text),
            LaidOutItem::Table(table) => {
                let mut parts = table.cells.iter().flat_map(|cell| &cell.parts);
                parts.any(|part| match part {
                    CellPart::Picture(picture) => picture.pressable,
                    CellPart::Text { text, .. } => has_picture(text),
                    CellPart::Formula(_) => false,
                })
            }
            _ => false,
        })
}

struct Walk<'a> {
    doc: &'a LaidOutDocument,
    controls: Option<&'a BlockControls>,
    scroll_x: &'a dyn Fn(usize) -> f32,
    /// Assistive technology asks. Otherwise only what takes the focus is listed.
    is_read: bool,
    texts: Vec<TextBlock<'a>>,
    /// The place of each node in the document's leaves and links.
    leaves: HashMap<usize, usize>,
    links: HashMap<usize, u32>,
    images: Vec<PressTarget>,
    tasks: u32,
    blocks: u32,
    reads: u64,
    /// The pictures of the table cell being walked that are still to come, last
    /// first, with the corner of their table.
    pictures_of_cell: Vec<(&'a LaidOutPicture, (f32, f32))>,
    formulas_of_cell: Vec<Rect>,
    is_in_link: bool,
}

/// Text that reads as one, however many nodes it is from.
#[derive(Clone, Debug, Default, PartialEq)]
struct Run {
    block: usize,
    range: Range<usize>,
}

impl<'a> Walk<'a> {
    fn blocks(&mut self, nodes: &[AstNode], lists: usize) -> Vec<Part> {
        let mut parts = Vec::new();
        for node in nodes {
            self.block(node, lists, &mut parts);
        }
        parts
    }

    fn block(&mut self, node: &AstNode, lists: usize, out: &mut Vec<Part>) {
        match node.node_type.as_str() {
            "BlankLine" => {}
            "Paragraph" => {
                let children = self.inline(node.children_slice());
                if holds_only_images(node) {
                    out.extend(children);
                } else {
                    self.wrap(Role::Paragraph, children, out, |_| {});
                }
            }
            "Heading" => {
                let level = node.attr("level").and_then(|level| level.parse().ok());
                let children = self.inline(node.children_slice());
                self.wrap(Role::Heading, children, out, |part| {
                    part.label = Some(node.plain_text());
                    part.level = Some(level.unwrap_or(1));
                });
            }
            "UnorderedList" | "OrderedList" => self.list(node, lists, out),
            "Blockquote" => {
                let control = self.block_control();
                let inside = self.blocks(node.children_slice(), lists);
                let children = control.into_iter().chain(inside).collect();
                self.wrap(Role::Blockquote, children, out, |_| {});
            }
            "Admonition" => {
                out.extend(self.text_of(node));
                out.extend(self.blocks(node.children_slice(), lists));
            }
            // JavaScript draws something else there.
            "CodeBlock" if !self.leaves.contains_key(&address(node)) => {}
            "CodeBlock" => {
                out.extend(self.text_of(node));
                out.extend(self.block_control());
            }
            "Table" => self.table(node, out),
            "ThematicBreak" => {
                if let Some(LaidOutItem::Box(rule)) = self.item_of(node) {
                    out.extend(self.read(Role::Splitter, &[rule.rect]));
                }
            }
            "Video" => {
                let link = self.links.get(&address(node)).copied();
                if let (Some(link), Some(LaidOutItem::Video(video))) = (link, self.item_of(node)) {
                    out.push(self.link(link, node, vec![video.rect], Vec::new()));
                }
            }
            "Image" | "LatexMathDisplay" => {
                out.extend(self.inline(std::slice::from_ref(node)));
            }
            _ if node.content.is_some() => {
                let children = self.inline(std::slice::from_ref(node));
                self.wrap(Role::Paragraph, children, out, |_| {});
            }
            _ => out.extend(self.blocks(node.children_slice(), lists)),
        }
    }

    fn list(&mut self, node: &AstNode, lists: usize, out: &mut Vec<Part>) {
        let start = node.attr("start").and_then(|start| start.parse().ok());
        let mut number: i64 = start.unwrap_or(1);
        let mut items = Vec::new();
        for item in node.children_slice() {
            let task = is_task(item).then(|| self.task(item)).flatten();
            let children = item.children_slice();
            // The first paragraph, or the bare text of a tight item, is the item's line.
            let (line, rest) = match children.first() {
                Some(first) if first.node_type == "Paragraph" => {
                    (first.children_slice(), &children[1..])
                }
                _ => {
                    let line = children.iter().take_while(|node| !is_block(node));
                    children.split_at(line.count())
                }
            };
            let line = self.inline(line);
            let rest = self.blocks(rest, lists + 1);
            let mut marker = None;
            if let Some(first) = line.first().or(rest.first()).filter(|_| !is_task(item)) {
                let rect = Rect {
                    x: first.bounds.x - MARKER_ROOM,
                    y: first.bounds.y,
                    width: MARKER_ROOM,
                    height: first.bounds.h.min(MARKER_ROOM),
                };
                marker = self.read(Role::ListMarker, &[rect]).map(|mut part| {
                    part.value = Some(match (node.node_type.as_str(), lists) {
                        ("OrderedList", _) => format!("{number}. "),
                        (_, 0) => "\u{2022} ".to_string(),
                        (_, 1) => "\u{25e6} ".to_string(),
                        _ => "\u{25a0} ".to_string(),
                    });
                    part
                });
            }
            number += 1;
            let parts = marker.into_iter().chain(task).chain(line).chain(rest);
            self.wrap(Role::ListItem, parts.collect(), &mut items, |part| {
                part.level = Some(lists + 1);
            });
        }
        self.wrap(Role::List, items, out, |_| {});
    }

    fn task(&mut self, item: &AstNode) -> Option<Part> {
        let index = self.tasks;
        self.tasks += 1;
        let task = self.doc.tasks.get(index as usize)?;
        let rect = checkbox_box(self.atom_of(item)?.1);
        Some(Part {
            label: Some(format!("Task: {}", task.text)),
            checked: Some(task.checked),
            is_disabled: !self.doc.toggles_tasks,
            focus: Some(PartFocus {
                around: vec![rect_f(rect)],
                ..Default::default()
            }),
            ..Part::new(Stop::Task(index).id(), Role::CheckBox, rect_f(rect))
        })
    }

    fn table(&mut self, node: &AstNode, out: &mut Vec<Part>) {
        // A table has no leaf of its own, so its first cell tells which one it is.
        let Some((item, table)) = self.table_of(node) else {
            return;
        };
        let corner = (table.rect.x - (self.scroll_x)(item), table.rect.y);
        let mut cells = table.cells.iter();
        let mut groups = Vec::new();
        for group in node.children_slice() {
            let is_head = group.node_type == "TableHead";
            let mut rows = Vec::new();
            for row in group.children_slice() {
                let mut parts = Vec::new();
                for cell in row.children_slice() {
                    let Some(laid_out) = cells.next() else {
                        continue;
                    };
                    let pictures = laid_out.parts.iter().rev().filter_map(|part| match part {
                        CellPart::Picture(picture) => Some((picture, corner)),
                        CellPart::Text { .. } | CellPart::Formula(_) => None,
                    });
                    self.pictures_of_cell = pictures.collect();
                    let formulas = laid_out.parts.iter().rev().filter_map(|part| match part {
                        CellPart::Formula(formula) => Some(formula.rect.moved(corner.0, corner.1)),
                        _ => None,
                    });
                    self.formulas_of_cell = formulas.collect();
                    let children = self.inline(cell.children_slice());
                    self.pictures_of_cell.clear();
                    let role = if is_head {
                        Role::ColumnHeader
                    } else {
                        Role::Cell
                    };
                    self.wrap(role, children, &mut parts, |part| {
                        part.label = Some(cell.plain_text());
                        part.bounds = rect_f(laid_out.rect.moved(corner.0, corner.1));
                    });
                }
                self.wrap(Role::Row, parts, &mut rows, |_| {});
            }
            if is_head {
                self.wrap(Role::RowGroup, rows, &mut groups, |_| {});
            } else {
                groups.extend(rows);
            }
        }
        self.wrap(Role::Table, groups, out, |part| {
            part.bounds = rect_f(table.rect);
        });
    }

    fn table_of(&self, node: &AstNode) -> Option<(usize, &'a crate::layout::LaidOutTable)> {
        let leaf = self.first_leaf(node)?;
        let item = match self.texts.get(self.doc.leaves[leaf].block)?.source {
            crate::selection::BlockSource::TableCell { item, .. } => item,
            crate::selection::BlockSource::Item(_) => return None,
        };
        match &self.doc.items[item] {
            LaidOutItem::Table(table) => Some((item, table)),
            _ => None,
        }
    }

    fn first_leaf(&self, node: &AstNode) -> Option<usize> {
        let own = self.leaves.get(&address(node)).copied();
        own.filter(|leaf| !self.doc.leaves[*leaf].is_gap())
            .or_else(|| {
                let mut children = node.children_slice().iter();
                children.find_map(|child| self.first_leaf(child))
            })
    }

    /// The parts of text, links and what else is on lines.
    fn inline(&mut self, nodes: &[AstNode]) -> Vec<Part> {
        let mut parts = Vec::new();
        let mut run = Run::default();
        self.inline_into(nodes, &mut run, &mut parts);
        self.flush(&mut run, &mut parts);
        parts
    }

    fn inline_into(&mut self, nodes: &[AstNode], run: &mut Run, out: &mut Vec<Part>) {
        for node in nodes {
            let role = match node.node_type.as_str() {
                "Strong" => Role::Strong,
                "Emphasis" => Role::Emphasis,
                "Strikethrough" => Role::ContentDeletion,
                "Highlight" => Role::Mark,
                "Code" => Role::Code,
                "Link" => {
                    let Some(link) = self.links.get(&address(node)).copied() else {
                        self.inline_into(node.children_slice(), run, out);
                        continue;
                    };
                    self.flush(run, out);
                    let was_in_link = std::mem::replace(&mut self.is_in_link, true);
                    let children = self.inline(node.children_slice());
                    self.is_in_link = was_in_link;
                    let around = self.rects_of(link, node);
                    if !around.is_empty() {
                        out.push(self.link(link, node, around, children));
                    }
                    continue;
                }
                "Image" => {
                    self.flush(run, out);
                    out.extend(self.image(node));
                    continue;
                }
                "LatexMathInline" | "LatexMathDisplay" => {
                    self.flush(run, out);
                    out.extend(self.math(node));
                    continue;
                }
                _ => {
                    self.extend(node, run, out);
                    self.inline_into(node.children_slice(), run, out);
                    continue;
                }
            };
            self.flush(run, out);
            let mut children = Vec::new();
            let mut inside = Run::default();
            self.extend(node, &mut inside, &mut children);
            self.inline_into(node.children_slice(), &mut inside, &mut children);
            self.flush(&mut inside, &mut children);
            self.wrap(role, children, out, |_| {});
        }
    }

    /// Adds the text of a leaf to `run`, or starts another one with it.
    fn extend(&mut self, node: &AstNode, run: &mut Run, out: &mut Vec<Part>) {
        let Some((block, range)) = self.range_of(node).filter(|_| self.is_read) else {
            return;
        };
        if run.block == block && run.range.end == range.start && !run.range.is_empty() {
            run.range.end = range.end;
        } else {
            self.flush(run, out);
            *run = Run { block, range };
        }
    }

    fn flush(&mut self, run: &mut Run, out: &mut Vec<Part>) {
        let run = std::mem::take(run);
        out.extend(self.text(run.block, run.range));
    }

    fn text(&mut self, block: usize, range: Range<usize>) -> Option<Part> {
        let layout = self.texts.get(block)?.text.filter(|_| self.is_read)?;
        let text = layout.text.visible(range.clone());
        if text.is_empty() {
            return None;
        }
        let rects = self.placed(block, layout.font_rects(range));
        let mut part = self.read(Role::Label, &rects)?;
        part.value = Some(text);
        Some(part)
    }

    /// The whole text a block draws for `node`.
    fn text_of(&mut self, node: &AstNode) -> Option<Part> {
        let (block, _) = self.range_of(node)?;
        let end = self.texts.get(block)?.text?.text.text.len();
        self.text(block, 0..end)
    }

    fn math(&mut self, node: &AstNode) -> Option<Part> {
        let rect = if let Some(LaidOutItem::Formula(formula)) = self.item_of(node) {
            formula.rect
        } else if self.range_of(node).is_none() {
            self.formulas_of_cell.pop()?
        } else {
            let (block, range) = self.range_of(node)?;
            let text = self.texts.get(block)?.text?;
            let atoms = text
                .atoms()
                .filter(|(atom, _)| range.contains(&atom.offset));
            let mut rects: Vec<Rect> = atoms.map(|(_, rect)| rect).collect();
            if rects.is_empty() {
                rects = text.font_rects(range);
            }
            union(&self.placed(block, rects))?
        };
        let mut part = self.read(Role::Math, &[rect])?;
        part.label = Some(node.plain_text());
        Some(part)
    }

    fn image(&mut self, node: &AstNode) -> Option<Part> {
        let (rect, radius, alt_text, url) = match self.atom_of(node) {
            Some((atom, rect)) => match &atom.kind {
                AtomKind::Image { url, alt_text, .. } => (rect, 0.0, alt_text, url),
                _ => return None,
            },
            None if self.range_of(node).is_some() => return self.text_of_broken(node),
            None => {
                let cell = self.pictures_of_cell.pop();
                let (picture, (x, y)) = match (cell, self.item_of(node)) {
                    (Some(picture), _) => picture,
                    (None, Some(LaidOutItem::Picture(picture))) => (picture, (0.0, 0.0)),
                    _ => return None,
                };
                let rect = picture.rect.moved(x, y);
                (rect, picture.radius, &picture.alt_text, &picture.url)
            }
        };
        let label = Some(image_label(node, url));
        let description = image_title(node);
        if self.is_in_link || !self.doc.presses_images {
            let mut part = self.read(Role::Image, &[rect])?;
            part.label = label;
            part.description = description;
            return Some(part);
        }
        let index = self.images.len() as u32;
        self.images.push(PressTarget::Image {
            url: url.clone(),
            alt_text: alt_text.clone(),
        });
        Some(Part {
            label,
            description,
            focus: Some(PartFocus {
                around: vec![rect_f(rect)],
                radius,
                offset: None,
            }),
            ..Part::new(Stop::Image(index).id(), Role::Button, rect_f(rect))
        })
    }

    /// The words that stand for a picture that has no source to show.
    fn text_of_broken(&mut self, node: &AstNode) -> Option<Part> {
        let (block, range) = self.range_of(node)?;
        self.text(block, range)
    }

    fn link(&self, index: u32, node: &AstNode, around: Vec<Rect>, children: Vec<Part>) -> Part {
        let link = &self.doc.links[index as usize];
        let bounds = union(&around).unwrap_or_default();
        let name = node.plain_text();
        let name = match children.as_slice() {
            [only] if name.trim().is_empty() => only.label.clone(),
            _ => Some(name),
        };
        Part {
            label: name.or_else(|| link.title.clone()),
            description: link.title.clone(),
            url: Some(link.url.clone()),
            focus: Some(PartFocus {
                around: around.into_iter().map(rect_f).collect(),
                ..Default::default()
            }),
            children,
            ..Part::new(Stop::Link(index).id(), Role::Link, rect_f(bounds))
        }
    }

    /// The boxes of a link: those of its text, or its picture's.
    fn rects_of(&self, link: u32, node: &AstNode) -> Vec<Rect> {
        if let Some(leaf) = self.first_leaf(node) {
            let block = self.doc.leaves[leaf].block;
            let text = self.texts.get(block).and_then(|block| block.text);
            return text.map_or_else(Vec::new, |text| self.placed(block, text.link_rects(link)));
        }
        let mut pictures = self.doc.items.iter().enumerate();
        let picture = pictures.find_map(|(item, laid_out)| match laid_out {
            LaidOutItem::Picture(picture) => (picture.link == Some(link)).then_some(picture.rect),
            LaidOutItem::Table(table) => {
                let mut parts = table.cells.iter().flat_map(|cell| &cell.parts);
                let x = table.rect.x - (self.scroll_x)(item);
                parts.find_map(|part| match part {
                    CellPart::Picture(picture) if picture.link == Some(link) => {
                        Some(picture.rect.moved(x, table.rect.y))
                    }
                    _ => None,
                })
            }
            _ => None,
        });
        picture.into_iter().collect()
    }

    fn block_control(&mut self) -> Option<Part> {
        let index = self.blocks;
        self.blocks += 1;
        let block = self.doc.blocks.get(index as usize)?;
        let controls = self.controls?;
        let rect = RectF {
            x: block.rect.right() - controls.inset - controls.size,
            y: block.rect.y + controls.inset,
            w: controls.size,
            h: controls.size,
        };
        let label = match block.kind {
            ControlBlockKind::Code => &controls.code_label,
            ControlBlockKind::Quote => &controls.quote_label,
        };
        Some(Part {
            label: Some(label.clone()),
            focus: Some(PartFocus {
                around: vec![rect],
                radius: controls.radius,
                offset: Some(controls.ring_offset),
            }),
            ..Part::new(Stop::Block(index).id(), Role::Button, rect)
        })
    }

    /// Puts `children` in a part of their own, unless only the focus matters or there
    /// are none.
    fn wrap(
        &mut self,
        role: Role,
        children: Vec<Part>,
        out: &mut Vec<Part>,
        describe: impl FnOnce(&mut Part),
    ) {
        if !self.is_read {
            out.extend(children);
            return;
        }
        let rects: Vec<Rect> = children.iter().map(|child| rect(child.bounds)).collect();
        let is_empty_cell = matches!(role, Role::Cell | Role::ColumnHeader);
        if rects.is_empty() && !is_empty_cell {
            return;
        }
        let mut part = Part::new(
            self.next_id(),
            role,
            rect_f(union(&rects).unwrap_or_default()),
        );
        part.children = children;
        describe(&mut part);
        out.push(part);
    }

    fn read(&mut self, role: Role, rects: &[Rect]) -> Option<Part> {
        let bounds = union(rects).filter(|_| self.is_read)?;
        Some(Part::new(self.next_id(), role, rect_f(bounds)))
    }

    fn next_id(&mut self) -> u64 {
        self.reads += 1;
        READ_IDS + self.reads
    }

    /// The block of text `node` is in and where in it.
    fn range_of(&self, node: &AstNode) -> Option<(usize, Range<usize>)> {
        let index = *self.leaves.get(&address(node))?;
        let leaf = self.doc.leaves.get(index).filter(|leaf| !leaf.is_gap())?;
        let mut after = self.doc.leaves[index + 1..].iter();
        let next = after.find(|next| !next.is_gap());
        let end = match next.filter(|next| next.block == leaf.block) {
            Some(next) => next.offset,
            None => self.texts.get(leaf.block)?.text?.text.text.len(),
        };
        Some((leaf.block, leaf.offset..end))
    }

    /// The atom `node` is drawn as, and its box.
    fn atom_of(&self, node: &AstNode) -> Option<(&'a crate::inline::Atom, Rect)> {
        let (block, range) = self.range_of(node)?;
        let text = self.texts.get(block)?.text?;
        let (atom, rect) = text.atoms().find(|(atom, _)| atom.offset == range.start)?;
        let rect = self.placed(block, vec![rect]).pop()?;
        Some((atom, rect))
    }

    /// The item a node without text is drawn as.
    fn item_of(&self, node: &AstNode) -> Option<&'a LaidOutItem> {
        let leaf = self.doc.leaves.get(*self.leaves.get(&address(node))?)?;
        self.doc.items.get(leaf.item?)
    }

    /// Boxes in a block of text, moved to where they are in the document.
    fn placed(&self, block: usize, mut rects: Vec<Rect>) -> Vec<Rect> {
        let block = &self.texts[block];
        let scrolled = block.text_scroll.map_or(0.0, self.scroll_x);
        for rect in &mut rects {
            *rect = rect.moved(block.origin.0 - scrolled, block.origin.1);
        }
        rects
    }
}

fn rect_f(rect: Rect) -> RectF {
    RectF {
        x: rect.x,
        y: rect.y,
        w: rect.width,
        h: rect.height,
    }
}

fn rect(rect: RectF) -> Rect {
    Rect {
        x: rect.x,
        y: rect.y,
        width: rect.w,
        height: rect.h,
    }
}

fn union(rects: &[Rect]) -> Option<Rect> {
    rects.iter().copied().reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Rect {
            x,
            y,
            width: a.right().max(b.right()) - x,
            height: a.bottom().max(b.bottom()) - y,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::layout_document;
    use serde_json::{json, Value};

    const PNG: &str = "data:image/png;base64,iVBORw0KGgo=";

    fn text(content: &str) -> Value {
        json!({ "type": "Text", "content": content })
    }

    fn node(kind: &str, children: Value) -> Value {
        json!({ "type": kind, "children": children })
    }

    fn link(url: &str, children: Value) -> Value {
        json!({ "type": "Link", "attributes": { "url": url }, "children": children })
    }

    fn image(alt: &str, title: &str) -> Value {
        json!({ "type": "Image", "attributes": { "url": PNG, "alt": alt, "title": title } })
    }

    /// Without fonts a character is 10 wide and a line 20 high.
    fn parts_of(children: Value, wanted: PartsWanted) -> DocumentParts {
        let block = json!({ "fontSize": 20.0, "lineHeight": 20.0 });
        let snapshot: MarkdownSnapshot = serde_json::from_value(json!({
            "ast": node("Document", children),
            "contentHash": 1,
            "selectable": true,
            "enableImagePress": true,
            "desktop": {
                "inertLinks": ["paseo:pending"],
                "embeds": { "language": "mermaid", "heights": [80] },
                "blockControls": {
                    "codeLabel": "Copy code", "quoteLabel": "Copy quote",
                    "size": 20.0, "inset": 8.0, "radius": 6.0, "ringOffset": -2.0,
                },
            },
            "style": {
                "paragraph": block, "list": block, "table": block, "codeBlock": block,
                "h2": block,
            },
        }))
        .expect("snapshot");
        let doc = layout_document(&snapshot, Some(300.0), 0.0);
        document_parts(&snapshot, &doc, &|_| 0.0, wanted)
    }

    /// One line for each part, indented by its depth.
    fn outline(parts: &[Part]) -> Vec<String> {
        fn write(parts: &[Part], depth: usize, out: &mut Vec<String>) {
            for part in parts {
                let name = part.label.as_deref().or(part.value.as_deref());
                let stop = if part.focus.is_some() { " *" } else { "" };
                out.push(format!(
                    "{}{:?} {:?}{stop}",
                    "  ".repeat(depth),
                    part.role,
                    name.unwrap_or("")
                ));
                write(&part.children, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        write(parts, 0, &mut out);
        out
    }

    fn read(children: Value) -> Vec<String> {
        outline(&parts_of(children, PartsWanted::All).parts)
    }

    #[test]
    fn text_reads_as_one_run_until_its_role_changes() {
        let children = json!([
            { "type": "Heading", "attributes": { "level": "2" }, "children": [text("Title")] },
            node("Paragraph", json!([
                text("Plain "), text("& more"), { "type": "SoftBreak" },
                node("Strong", json!([text("bold")])),
                { "type": "Code", "content": "code" },
                node("Strikethrough", json!([text("gone")])),
            ])),
            { "type": "ThematicBreak" },
        ]);
        assert_eq!(
            read(children),
            [
                r#"Heading "Title""#,
                r#"  Label "Title""#,
                r#"Paragraph """#,
                r#"  Label "Plain & more ""#,
                r#"  Strong """#,
                r#"    Label "bold""#,
                r#"  Code """#,
                r#"    Label "code""#,
                r#"  ContentDeletion """#,
                r#"    Label "gone""#,
                r#"Splitter """#,
            ]
        );
    }

    #[test]
    fn links_and_pictures_take_the_focus_and_blocked_links_are_text() {
        let children = json!([node(
            "Paragraph",
            json!([
                text("See "),
                link(
                    "https://example.com",
                    json!([text("the "), node("Strong", json!([text("docs")]))])
                ),
                link("paseo:pending", json!([text(" and nothing")])),
                image("A cat", "Tom"),
                link("https://example.com/cat", json!([image("Linked", "")])),
            ])
        )]);
        assert_eq!(
            read(children.clone()),
            [
                r#"Paragraph """#,
                r#"  Label "See ""#,
                r#"  Link "the docs" *"#,
                r#"    Label "the ""#,
                r#"    Strong """#,
                r#"      Label "docs""#,
                r#"  Label " and nothing""#,
                r#"  Button "A cat" *"#,
                r#"  Link "Linked" *"#,
                r#"    Image "Linked""#,
            ]
        );
        let stops = parts_of(children, PartsWanted::FocusStops);
        assert_eq!(
            outline(&stops.parts),
            [
                r#"Link "the docs" *"#,
                r#"Button "A cat" *"#,
                r#"Link "Linked" *"#
            ]
        );
        assert_eq!(stops.parts[1].description.as_deref(), Some("Tom"));
        assert_eq!(
            stops.images,
            [PressTarget::Image {
                url: PNG.to_string(),
                alt_text: "A cat".to_string(),
            }]
        );
    }

    #[test]
    fn a_wrapped_link_is_a_box_for_each_line() {
        let words = "word ".repeat(12);
        let children = json!([node(
            "Paragraph",
            json!([
                text("ab "),
                link("https://example.com", json!([text(words.trim())]))
            ])
        )]);
        let parts = parts_of(children, PartsWanted::FocusStops).parts;
        let around = &parts[0].focus.as_ref().expect("a stop").around;
        assert_eq!(around.len(), 3);
        assert_eq!((around[0].x, around[1].x), (30.0, 0.0));
        // Four letters, and not the space the row breaks at.
        assert_eq!(around[1].w % 50.0, 40.0);
        assert_eq!(around[1].y - around[0].y, 20.0);
        assert_eq!(parts[0].bounds.h, 40.0 + around[2].h);
    }

    #[test]
    fn lists_have_markers_and_tasks_a_checkbox() {
        let item = |children: Value| node("ListItem", children);
        let task = json!({
            "type": "ListItem",
            "attributes": { "isTask": "true", "taskChecked": "true" },
            "children": [node("Paragraph", json!([text("Done")]))],
        });
        let children = json!([
            { "type": "OrderedList", "attributes": { "start": "3" }, "children": [
                item(json!([
                    node("Paragraph", json!([text("Three")])),
                    node("UnorderedList", json!([item(json!([text("Inner")]))])),
                    node("Paragraph", json!([text("More")])),
                ])),
            ] },
            node("UnorderedList", json!([task])),
        ]);
        let parts = parts_of(children, PartsWanted::All).parts;
        assert_eq!(
            outline(&parts),
            [
                r#"List """#,
                r#"  ListItem """#,
                r#"    ListMarker "3. ""#,
                r#"    Label "Three""#,
                r#"    List """#,
                r#"      ListItem """#,
                "        ListMarker \"\u{25e6} \"",
                r#"        Label "Inner""#,
                r#"    Paragraph """#,
                r#"      Label "More""#,
                r#"List """#,
                r#"  ListItem """#,
                r#"    CheckBox "Task: Done" *"#,
                r#"    Label "Done""#,
            ]
        );
        assert_eq!(parts[0].children[0].children[2].children[0].level, Some(2));
        let task = &parts[1].children[0].children[0];
        assert_eq!((task.checked, task.is_disabled), (Some(true), true));
    }

    #[test]
    fn a_table_has_its_rows_and_named_cells() {
        let cell = |children: Value| node("TableCell", children);
        let children = json!([
            node("Paragraph", json!([text("Before")])),
            node(
                "Table",
                json!([
                    node(
                        "TableHead",
                        json!([node(
                            "TableRow",
                            json!([cell(json!([text("Head")])), cell(json!([])),])
                        )])
                    ),
                    node(
                        "TableBody",
                        json!([node(
                            "TableRow",
                            json!([
                                cell(json!([link("https://example.com", json!([text("cell")]))])),
                                cell(json!([
                                    image("Pic", ""),
                                    link("https://example.com/a", json!([image("Two", "")]))
                                ])),
                            ])
                        )])
                    ),
                ])
            ),
        ]);
        let parts = parts_of(children, PartsWanted::All).parts;
        assert_eq!(
            outline(&parts[1..]),
            [
                r#"Table """#,
                r#"  RowGroup """#,
                r#"    Row """#,
                r#"      ColumnHeader "Head""#,
                r#"        Label "Head""#,
                r#"      ColumnHeader """#,
                r#"  Row """#,
                r#"    Cell "cell""#,
                r#"      Link "cell" *"#,
                r#"        Label "cell""#,
                r#"    Cell "PicTwo""#,
                r#"      Button "Pic" *"#,
                r#"      Link "Two" *"#,
                r#"        Image "Two""#,
            ]
        );
    }

    #[test]
    fn a_display_formula_in_a_line_or_a_cell_is_read_where_it_is() {
        let formula = node("LatexMathDisplay", json!([text("a+b")]));
        let row = node(
            "TableRow",
            json!([
                node("TableCell", json!([text("x "), formula, text(" y")])),
                node("TableCell", json!([formula])),
            ]),
        );
        let children = json!([
            node("Paragraph", json!([text("x "), formula, text(" y")])),
            node("Table", json!([node("TableBody", json!([row]))])),
        ]);
        let parts = parts_of(children, PartsWanted::All).parts;
        assert_eq!(
            outline(&parts),
            [
                r#"Paragraph """#,
                r#"  Label "x""#,
                r#"  Math "a+b""#,
                r#"  Label "y""#,
                r#"Table """#,
                r#"  Row """#,
                r#"    Cell "x a+b y""#,
                r#"      Label "x""#,
                r#"      Math "a+b""#,
                r#"      Label "y""#,
                r#"    Cell "a+b""#,
                r#"      Math "a+b""#,
            ]
        );
        let row = &parts[1].children[0];
        for (cell, part) in [(0, 1), (1, 0)] {
            let cell = &row.children[cell];
            let formula = cell.children[part].bounds;
            assert!(formula.x >= cell.bounds.x);
            assert!(formula.y >= cell.bounds.y);
            assert!(formula.y + formula.h <= cell.bounds.y + cell.bounds.h);
        }
    }

    #[test]
    fn blocks_have_the_control_the_app_draws_on_them() {
        let children = json!([
            { "type": "CodeBlock", "children": [text("let a;\n")] },
            node("Blockquote", json!([
                node("Paragraph", json!([text("Quoted")])),
                { "type": "CodeBlock", "children": [text("b\n")] },
            ])),
            { "type": "Admonition", "attributes": { "admonitionType": "tip" }, "children": [
                node("Paragraph", json!([text("Inside")])),
            ] },
        ]);
        let parts = parts_of(children.clone(), PartsWanted::All).parts;
        assert_eq!(
            outline(&parts),
            [
                r#"Label "let a;""#,
                r#"Button "Copy code" *"#,
                r#"Blockquote """#,
                r#"  Button "Copy quote" *"#,
                r#"  Paragraph """#,
                r#"    Label "Quoted""#,
                r#"  Label "b""#,
                r#"  Button "Copy code" *"#,
                r#"Label "Tip""#,
                r#"Paragraph """#,
                r#"  Label "Inside""#,
            ]
        );
        assert_eq!((parts[1].bounds.x, parts[1].bounds.y), (272.0, 8.0));
        let stops = parts_of(children, PartsWanted::FocusStops).parts;
        let ids: Vec<_> = stops.iter().map(|part| Stop::from_id(part.id)).collect();
        assert_eq!(ids, [0, 1, 2].map(|index| Some(Stop::Block(index))));
    }

    #[test]
    fn what_the_app_draws_over_the_text_has_no_part_here() {
        let diagram = json!({
            "type": "CodeBlock", "attributes": { "language": "mermaid" },
            "children": [text("graph TD\n")],
        });
        let children = json!([
            node(
                "Blockquote",
                json!([diagram, node("Paragraph", json!([text("Below")]))])
            ),
            diagram,
        ]);
        let parts = parts_of(children, PartsWanted::All).parts;
        // The second one still shows its code, with the control after the quote's.
        assert_eq!(
            outline(&parts),
            [
                r#"Blockquote """#,
                r#"  Button "Copy quote" *"#,
                r#"  Paragraph """#,
                r#"    Label "Below""#,
                r#"Label "graph TD""#,
                r#"Button "Copy code" *"#,
            ]
        );
        assert_eq!(Stop::from_id(parts[2].id), Some(Stop::Block(1)));
    }

    #[test]
    fn plain_text_has_no_stops() {
        let children = json!([node("Paragraph", json!([text("Nothing here")]))]);
        assert!(parts_of(children, PartsWanted::FocusStops).parts.is_empty());
    }
}
