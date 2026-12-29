//! What copying writes: Markdown as the web build's copy gets it from Turndown,
//! and the same as HTML.
//!
//! A mark is written only when everything it marks is selected and the selection
//! goes on past it. The text of a heading alone copies as that text, and so does a
//! part of a bold word.

use crate::builder::{image_alt, is_inner_block};
use crate::layout::{LaidOutDocument, Link};
use crate::model::{AstNode, DesktopOptions, MarkdownSnapshot};
use crate::selection::text_blocks;
use react_native_gpui::extensions::selection::{CopiedText, SelectedText, TextPosition};
use std::collections::HashMap;
use std::ops::Range;

/// Where a node without nodes of its own is in the text of a document.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Leaf {
    /// The [`address`] of the node.
    pub node: usize,
    /// The block of text it is in, as the selection counts them.
    pub block: usize,
    /// Where its text starts. It ends where the next one starts.
    pub offset: usize,
    kind: LeafKind,
    /// The item of the document a picture, rule or formula is drawn as.
    pub item: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeafKind {
    Text,
    /// A picture or a rule, which is ahead of the block.
    Gap,
    /// A table cell without text.
    BlankCell,
}

impl Leaf {
    pub fn text(node: &AstNode, block: usize, offset: usize) -> Self {
        Self {
            node: address(node),
            block,
            offset,
            kind: LeafKind::Text,
            item: None,
        }
    }

    pub fn gap(node: &AstNode, block: usize, item: usize) -> Self {
        Self {
            kind: LeafKind::Gap,
            item: Some(item),
            ..Self::text(node, block, 0)
        }
    }

    pub fn is_gap(&self) -> bool {
        self.kind == LeafKind::Gap
    }

    /// Whether a selection takes the picture, rule or formula with it.
    pub fn is_selected_gap(&self, selected: SelectedText) -> bool {
        self.is_gap() && selected_leaf(self, "", 0, selected).is_selected
    }

    pub fn blank_cell(node: &AstNode, block: usize) -> Self {
        Self {
            kind: LeafKind::BlankCell,
            ..Self::text(node, block, 0)
        }
    }
}

/// Names a node for as long as its document lives.
pub(crate) fn address(node: &AstNode) -> usize {
    std::ptr::from_ref(node) as usize
}

/// The Markdown of whole blocks.
pub(crate) fn copy_blocks(blocks: &[AstNode], options: &DesktopOptions) -> CopiedText {
    let copy = Copy {
        part: None,
        images: &options.image_sources,
    };
    written(&copy.nodes(blocks))
}

/// A link of a document as HTML.
pub(crate) fn link_html(snapshot: &MarkdownSnapshot, link: &Link) -> String {
    find(&snapshot.ast, &|node| address(node) == link.node).map_or_else(String::new, |node| {
        copy_blocks(std::slice::from_ref(node), &snapshot.desktop).html
    })
}

/// The Markdown of what is selected of a document. Code copies without its fence
/// when nothing else is selected, also outside the document, which `is_all` says.
pub(crate) fn copy_selected(
    snapshot: &MarkdownSnapshot,
    doc: &LaidOutDocument,
    selected: SelectedText,
    is_all: bool,
) -> CopiedText {
    let part = SelectedPart::new(doc, selected);
    if let Some(code) = part.only_code(&snapshot.ast).filter(|_| is_all) {
        return code;
    }
    let copy = Copy {
        part: Some(part),
        images: &snapshot.desktop.image_sources,
    };
    written(&copy.node(&snapshot.ast))
}

fn written(nodes: &[Out]) -> CopiedText {
    let mut html = String::new();
    write_html(nodes, &mut html);
    CopiedText {
        plain: markdown(nodes, false).trim().to_string(),
        html,
    }
}

struct Copy<'a> {
    /// `None` when all of it is copied.
    part: Option<SelectedPart<'a>>,
    /// Where images are from, by the URL they are shown from.
    images: &'a HashMap<String, String>,
}

struct SelectedPart<'a> {
    leaves: Vec<SelectedLeaf<'a>>,
    by_node: HashMap<usize, usize>,
    /// The leaves the selection starts and ends in. One that starts or ends past
    /// this document has none.
    first: Option<usize>,
    last: Option<usize>,
    /// The leaf that is all there is selected.
    only: Option<usize>,
}

struct SelectedLeaf<'a> {
    text: &'a str,
    is_selected: bool,
    is_whole: bool,
    /// The selection starts or ends in its block.
    is_edge: bool,
}

impl<'a> SelectedPart<'a> {
    fn new(doc: &'a LaidOutDocument, selected: SelectedText) -> Self {
        let blocks = text_blocks(doc);
        let mut leaves = Vec::with_capacity(doc.leaves.len());
        for (index, leaf) in doc.leaves.iter().enumerate() {
            let text = blocks
                .get(leaf.block)
                .and_then(|block| block.text)
                .map_or("", |text| text.text.text.as_str());
            let next = doc.leaves.get(index + 1);
            let end = next
                .filter(|next| next.block == leaf.block && next.kind == LeafKind::Text)
                .map_or(text.len(), |next| next.offset.min(text.len()));
            leaves.push(selected_leaf(leaf, text, end, selected));
        }
        let first = leaves.iter().position(|leaf| leaf.is_selected);
        let last = leaves.iter().rposition(|leaf| leaf.is_selected);
        let holds = |index: &usize, place: Option<TextPosition>| {
            let leaf = &doc.leaves[*index];
            place.is_some_and(|place| place.block == leaf.block) && leaf.kind == LeafKind::Text
        };
        Self {
            only: first.filter(|_| first == last),
            first: first.filter(|index| holds(index, selected.start)),
            last: last.filter(|index| holds(index, selected.end)),
            by_node: doc
                .leaves
                .iter()
                .enumerate()
                .map(|(index, leaf)| (leaf.node, index))
                .collect(),
            leaves,
        }
    }

    /// The leaves of a node, from the first to the last.
    fn span(&self, node: &AstNode) -> Option<(usize, usize)> {
        let own = self.by_node.get(&address(node)).map(|&leaf| (leaf, leaf));
        let children = node
            .children_slice()
            .iter()
            .filter_map(|child| self.span(child));
        own.into_iter()
            .chain(children)
            .reduce(|all, next| (all.0.min(next.0), all.1.max(next.1)))
    }

    fn leaves_of(&self, node: &AstNode) -> &[SelectedLeaf<'a>] {
        self.span(node)
            .map_or(&[], |(first, last)| &self.leaves[first..=last])
    }

    fn holds(&self, node: &AstNode, leaf: Option<usize>) -> bool {
        leaf.zip(self.span(node))
            .is_some_and(|(leaf, (first, last))| (first..=last).contains(&leaf))
    }

    fn leaf(&self, node: &AstNode) -> Option<&SelectedLeaf<'a>> {
        self.leaves.get(*self.by_node.get(&address(node))?)
    }

    /// The selected code, if there is nothing but a piece of it.
    fn only_code(&self, root: &AstNode) -> Option<CopiedText> {
        let index = self.only?;
        let node = find(root, &|node| {
            self.by_node.get(&address(node)) == Some(&index)
        })?;
        let is_block = match node.node_type.as_str() {
            "Code" => false,
            "CodeBlock" => true,
            _ => return None,
        };
        let text = self.leaves[index].text;
        let code = text.trim_end_matches(char::is_whitespace);
        // Only what follows a line break goes, spaces at the end of a line stay.
        let kept = text[code.len()..]
            .find('\n')
            .unwrap_or(text.len() - code.len());
        let code = &text[..code.len() + kept];
        let mut html = String::new();
        if is_block && code.contains('\n') {
            html.push_str("<pre><code");
            if let Some(language) = language_of(node) {
                html.push_str(&format!(" class=\"language-{}\"", quoted(language)));
            }
            html.push_str(&format!(">{}</code></pre>", quoted(code)));
        } else {
            html = quoted(code);
        }
        Some(CopiedText {
            plain: code.to_string(),
            html,
        })
    }
}

fn find<'n>(node: &'n AstNode, is_it: &dyn Fn(&AstNode) -> bool) -> Option<&'n AstNode> {
    if is_it(node) {
        return Some(node);
    }
    node.children_slice()
        .iter()
        .find_map(|child| find(child, is_it))
}

fn selected_leaf<'a>(
    leaf: &Leaf,
    text: &'a str,
    end: usize,
    selected: SelectedText,
) -> SelectedLeaf<'a> {
    let start = leaf.offset.min(end);
    let is_edge = [selected.start, selected.end]
        .into_iter()
        .flatten()
        .any(|place| place.block == leaf.block);
    if leaf.kind != LeafKind::Text {
        let starts_before = selected.start.is_none_or(|place| match leaf.kind {
            LeafKind::Gap => place.block < leaf.block,
            _ => place.block <= leaf.block,
        });
        let is_selected =
            starts_before && selected.end.is_none_or(|place| place.block >= leaf.block);
        return SelectedLeaf {
            text: "",
            is_selected,
            is_whole: is_selected,
            is_edge,
        };
    }
    let within = |place: TextPosition| match place.block.cmp(&leaf.block) {
        std::cmp::Ordering::Less => start,
        std::cmp::Ordering::Equal => boundary(text, place.offset).clamp(start, end),
        std::cmp::Ordering::Greater => end,
    };
    let range = selected.start.map_or(start, within)..selected.end.map_or(end, within);
    let is_covered = |place: Option<TextPosition>, is_past: fn(usize, usize) -> bool| {
        place.is_none_or(|place| is_past(place.block, leaf.block))
    };
    let is_empty = start == end
        && is_covered(selected.start, |place, own| place < own)
        && is_covered(selected.end, |place, own| place > own);
    SelectedLeaf {
        is_selected: range.start < range.end || is_empty,
        // A leaf without text is never what keeps a mark from being whole.
        is_whole: range == (start..end) || start == end,
        text: text.get(range).unwrap_or(""),
        is_edge,
    }
}

fn boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

impl Copy<'_> {
    fn is_selected(&self, node: &AstNode) -> bool {
        self.part.as_ref().is_none_or(|part| {
            let leaves = part.leaves_of(node);
            leaves.iter().any(|leaf| leaf.is_selected)
        })
    }

    /// Whether the selection starts or ends in a node, even with nothing of it.
    fn is_edge(&self, node: &AstNode) -> bool {
        self.part.as_ref().is_some_and(|part| {
            let leaves = part.leaves_of(node);
            leaves.iter().any(|leaf| leaf.is_edge)
        })
    }

    fn is_whole(&self, node: &AstNode) -> bool {
        self.part.as_ref().is_none_or(|part| {
            let leaves = part.leaves_of(node);
            !leaves.is_empty() && leaves.iter().all(|leaf| leaf.is_whole)
        })
    }

    fn holds_start(&self, node: &AstNode) -> bool {
        self.part
            .as_ref()
            .is_some_and(|part| part.holds(node, part.first))
    }

    /// Whether a node keeps its marks.
    fn keeps(&self, node: &AstNode) -> bool {
        let holds_end = self
            .part
            .as_ref()
            .is_some_and(|part| part.holds(node, part.last));
        self.is_whole(node) && !(self.holds_start(node) && holds_end)
    }

    fn text(&self, node: &AstNode) -> String {
        match &self.part {
            None => node.plain_text(),
            Some(part) => part.leaf(node).map_or("", |leaf| leaf.text).to_string(),
        }
    }

    fn nodes(&self, nodes: &[AstNode]) -> Vec<Out> {
        let is_block = |index: Option<usize>| {
            index
                .and_then(|index| nodes.get(index))
                .is_some_and(|node| is_inner_block(node, true))
        };
        let mut out = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            let mut written = self.node(node);
            // The line above or below a formula or a picture does not show the space beside it.
            if let [Out::Text(text)] = &mut written[..] {
                let source = node.plain_text();
                let is_whole = self.is_whole(node);
                if is_whole && is_block(index.checked_sub(1)) && !text.starts_with(' ') {
                    text.insert_str(0, &source[..usize::from(source.starts_with(' '))]);
                }
                if is_whole && is_block(Some(index + 1)) && !text.ends_with(' ') {
                    text.push_str(&" "[..usize::from(source.ends_with(' '))]);
                }
            }
            out.extend(written);
        }
        out
    }

    fn children(&self, node: &AstNode) -> Vec<Out> {
        self.nodes(node.children_slice())
    }

    fn node(&self, node: &AstNode) -> Vec<Out> {
        if !self.is_selected(node) {
            return Vec::new();
        }
        let block = |tag| vec![Out::Element(tag, self.children(node))];
        let marked = |tag| {
            if self.keeps(node) {
                block(tag)
            } else {
                self.children(node)
            }
        };
        match node.node_type.as_str() {
            "Paragraph" if node.attr("tight") == Some("true") => self.children(node),
            "Paragraph" => block(Tag::Paragraph),
            "Heading" if self.keeps(node) => {
                let level = node.attr("level").and_then(|level| level.parse().ok());
                block(Tag::Heading(level.unwrap_or(1)))
            }
            "Blockquote" if self.keeps(node) => block(Tag::Quote),
            "Heading" | "Blockquote" => block(Tag::Paragraph),
            "Admonition" => self.admonition(node),
            "UnorderedList" | "OrderedList" => self.list(node),
            "CodeBlock" => {
                let code = self.text(node);
                vec![Out::Code {
                    language: language_of(node).map(str::to_string),
                    code: code.strip_suffix('\n').unwrap_or(&code).to_string(),
                }]
            }
            "ThematicBreak" => vec![Out::Rule],
            "LatexMathDisplay" => vec![Out::Math(node.plain_text().trim().to_string())],
            "LatexMathInline" => vec![Out::Text(format!("${}$", node.plain_text()))],
            "Table" => self.table(node),
            "Image" | "Video" => {
                let url = node.attr("url").unwrap_or("");
                vec![Out::Picture {
                    url: self.images.get(url).map_or(url, String::as_str).to_string(),
                    alt: image_alt(node),
                }]
            }
            "Link" if node.attr("url").is_some_and(|url| !url.is_empty()) => marked(Tag::Link {
                url: node.attr("url").unwrap_or("").to_string(),
                title: node
                    .attr("title")
                    .filter(|title| !title.is_empty())
                    .map(str::to_string),
                is_recognized: node.attr("recognizedLink") == Some("true"),
            }),
            "Strong" => marked(Tag::Strong),
            "Emphasis" => marked(Tag::Emphasis),
            "Strikethrough" => marked(Tag::Strikethrough),
            "Code" if self.keeps(node) => vec![Out::InlineCode(self.text(node))],
            "Text" | "Code" => vec![Out::Text(self.text(node))],
            "SoftBreak" => vec![Out::Text(" ".to_string())],
            "LineBreak" => vec![Out::Break],
            _ if node.children_slice().is_empty() => {
                vec![Out::Text(self.text(node))]
            }
            _ => self.children(node),
        }
    }

    /// A callout is a quote with its type when it is copied whole. A selection
    /// takes what it shows: a title and text.
    fn admonition(&self, node: &AstNode) -> Vec<Out> {
        match self.part {
            None => {
                let name = node.attr("admonitionType").unwrap_or("note").to_uppercase();
                let title = Out::Text(format!("[!{name}]"));
                vec![Out::Element(Tag::Callout, {
                    let mut content = vec![title];
                    content.extend(self.children(node));
                    content
                })]
            }
            Some(_) => {
                let title = Out::Text(self.text(node));
                let mut content = vec![Out::Element(Tag::Paragraph, vec![title])];
                content.extend(self.children(node));
                content
            }
        }
    }

    fn list(&self, node: &AstNode) -> Vec<Out> {
        let start = (node.node_type == "OrderedList").then(|| {
            node.attr("start")
                .and_then(|start| start.parse::<usize>().ok())
                .unwrap_or(1)
        });
        let items = node.children_slice().iter().enumerate();
        let items: Vec<Out> = items
            .filter(|(_, item)| self.is_selected(item))
            .map(|(index, item)| {
                // The marker is ahead of the text, so an item the selection starts
                // in is without it.
                let is_kept = self.is_whole(item) && !self.holds_start(item);
                // The first paragraph is on the line of the marker.
                let mut content = match item.children_slice() {
                    [lead, rest @ ..] if lead.node_type == "Paragraph" => {
                        let mut content = self.children(lead);
                        content.extend(self.nodes(rest));
                        content
                    }
                    all => self.nodes(all),
                };
                if !is_kept {
                    return Out::Element(Tag::Paragraph, content);
                }
                if item.attr("isTask") == Some("true") {
                    let is_checked = item.attr("taskChecked") == Some("true");
                    let mark = if is_checked { "[x] " } else { "[ ] " };
                    content.insert(0, Out::Text(mark.to_string()));
                }
                let marker = match start {
                    Some(start) => format!("{}.", start + index),
                    None => "-".to_string(),
                };
                Out::Element(Tag::Item { marker }, content)
            })
            .collect();
        vec![Out::Element(Tag::List, items)]
    }

    /// A table keeps its form as long as its header is wide enough for its rows.
    fn table(&self, node: &AstNode) -> Vec<Out> {
        let mut head = Vec::new();
        let mut body = Vec::new();
        for section in node.children_slice() {
            for row in section.children_slice() {
                let cells: Vec<Cell> = row
                    .children_slice()
                    .iter()
                    .filter(|cell| self.is_selected(cell) || self.is_edge(cell))
                    .map(|cell| Cell {
                        align: match cell.attr("align") {
                            Some("center") => "center",
                            Some("right") => "right",
                            _ => "left",
                        },
                        content: self.children(cell),
                    })
                    .collect();
                if cells.is_empty() {
                    continue;
                }
                if section.node_type == "TableHead" {
                    head.push(cells);
                } else {
                    body.push(cells);
                }
            }
        }
        let columns: usize = head.iter().map(Vec::len).sum();
        if columns > 0 && body.iter().all(|row| row.len() <= columns) {
            return vec![Out::Table { head, body }];
        }
        let mut content = Vec::new();
        for cell in head.into_iter().chain(body).flatten() {
            if !content.is_empty() {
                content.push(Out::Text(" ".to_string()));
            }
            content.extend(cell.content);
        }
        vec![Out::Element(Tag::Paragraph, content)]
    }
}

fn language_of(node: &AstNode) -> Option<&str> {
    node.attr("language")?.split_whitespace().next()
}

/// What is copied, before it is written as either Markdown or HTML.
enum Out {
    Text(String),
    InlineCode(String),
    /// A formula in a block of its own.
    Math(String),
    Code {
        language: Option<String>,
        code: String,
    },
    Picture {
        url: String,
        alt: String,
    },
    Break,
    Rule,
    Table {
        head: Vec<Vec<Cell>>,
        body: Vec<Vec<Cell>>,
    },
    Element(Tag, Vec<Out>),
}

struct Cell {
    align: &'static str,
    content: Vec<Out>,
}

enum Tag {
    Paragraph,
    Heading(usize),
    Quote,
    Callout,
    List,
    Item {
        marker: String,
    },
    Strong,
    Emphasis,
    Strikethrough,
    Link {
        url: String,
        title: Option<String>,
        /// The app made it a link: it was plain text in the message.
        is_recognized: bool,
    },
}

/// Writes nodes the way Turndown does: what a node writes brings the line breaks it
/// wants around it, and the larger number of two neighbours counts.
fn markdown(nodes: &[Out], is_in_item: bool) -> String {
    let mut out = String::new();
    for (index, node) in nodes.iter().enumerate() {
        let ends_item = is_in_item && index + 1 == nodes.len();
        let next = markdown_of(node, ends_item);
        let before = out.trim_end_matches('\n').len();
        let after = next.trim_start_matches('\n');
        let breaks = (out.len() - before).max(next.len() - after.len()).min(2);
        out.truncate(before);
        out.push_str(&"\n\n"[..breaks]);
        out.push_str(after);
    }
    out
}

fn markdown_of(node: &Out, ends_item: bool) -> String {
    match node {
        Out::Text(text) => text.clone(),
        Out::InlineCode(code) => inline_code(code),
        Out::Math(source) => format!("\n\n$$\n{source}\n$$\n\n"),
        Out::Code { language, code } => {
            let fence = "`".repeat(fence_length(code));
            let language = language.as_deref().unwrap_or("");
            format!("\n\n{fence}{language}\n{code}\n{fence}\n\n")
        }
        Out::Picture { url, .. } if url.is_empty() => String::new(),
        Out::Picture { url, alt } => format!("![{alt}]({url})"),
        Out::Break => "  \n".to_string(),
        Out::Rule => "\n\n* * *\n\n".to_string(),
        Out::Table { head, body } => {
            let rule: Vec<&str> = head
                .iter()
                .flatten()
                .map(|cell| match cell.align {
                    "center" => ":-:",
                    "right" => "--:",
                    _ => ":--",
                })
                .collect();
            let mut lines: Vec<String> = head.iter().map(|row| table_row(row)).collect();
            lines.push(format!("| {} |", rule.join(" | ")));
            lines.extend(body.iter().map(|row| table_row(row)));
            format!("\n\n{}\n\n", lines.join("\n"))
        }
        Out::Element(tag, children) => element(tag, children, ends_item),
    }
}

fn table_row(cells: &[Cell]) -> String {
    let mut row = "|".to_string();
    for cell in cells {
        let content = markdown(&cell.content, false).replace('|', "\\|");
        let lines: Vec<&str> = content
            .trim_matches(' ')
            .split('\n')
            .map(str::trim_end)
            .collect();
        row.push_str(&format!(" {} |", lines.join("<br>")));
    }
    row
}

fn element(tag: &Tag, children: &[Out], ends_item: bool) -> String {
    let content = markdown(children, matches!(tag, Tag::Item { .. }));
    match tag {
        // Turndown drops the white space a block starts and ends with.
        Tag::Paragraph => match content.trim_matches(' ') {
            "" => "\n\n".to_string(),
            content => format!("\n\n{content}\n\n"),
        },
        Tag::Heading(level) => {
            let content = content.trim();
            match level {
                1 | 2 => {
                    let line = if *level == 1 { "=" } else { "-" };
                    let line = line.repeat(content.encode_utf16().count());
                    format!("\n\n{content}\n{line}\n\n")
                }
                _ => format!("\n\n{} {content}\n\n", "#".repeat(*level)),
            }
        }
        Tag::Quote | Tag::Callout => {
            let mut content = content.trim_matches('\n').to_string();
            if matches!(tag, Tag::Callout) {
                // The type is on the line right above the text.
                content = content.replacen("\n\n", "\n", 1);
            }
            format!("\n\n> {}\n\n", content.replace('\n', "\n> "))
        }
        Tag::List if ends_item => format!("\n{content}"),
        Tag::List => format!("\n\n{content}\n\n"),
        Tag::Item { marker } => {
            let content = content.trim_start_matches('\n');
            let text = content.trim_end_matches('\n');
            let mut item = format!("{marker} ");
            for (index, line) in text.split('\n').enumerate() {
                if index > 0 {
                    item.push('\n');
                    if !line.is_empty() {
                        item.push_str("    ");
                    }
                }
                item.push_str(line);
            }
            if text.len() < content.len() {
                item.push('\n');
            }
            item.push('\n');
            item
        }
        Tag::Strong => delimited(&content, "**"),
        Tag::Emphasis => delimited(&content, "_"),
        Tag::Strikethrough => delimited(&content, "~~"),
        Tag::Link {
            is_recognized: true,
            ..
        } => content,
        Tag::Link { url, title, .. } => {
            let url = url.replace('(', "\\(").replace(')', "\\)");
            let title = title
                .as_ref()
                .map(|title| format!(" \"{}\"", title.replace('"', "\\\"")))
                .unwrap_or_default();
            format!("[{content}]({url}{title})")
        }
    }
}

/// Puts a mark around text, inside the spaces it starts and ends with.
fn delimited(content: &str, mark: &str) -> String {
    let text = content.trim();
    if text.is_empty() {
        return content.to_string();
    }
    let start = content.len() - content.trim_start().len();
    let end = start + text.len();
    format!("{}{mark}{text}{mark}{}", &content[..start], &content[end..])
}

fn inline_code(code: &str) -> String {
    if code.is_empty() {
        return String::new();
    }
    let runs: Vec<usize> = code
        .split(|ch| ch != '`')
        .map(str::len)
        .filter(|&run| run > 0)
        .collect();
    let mut length = 1;
    while runs.contains(&length) {
        length += 1;
    }
    let mark = "`".repeat(length);
    let is_padded = code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty();
    let pad = if is_padded || code.starts_with('`') || code.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{mark}{pad}{code}{pad}{mark}")
}

/// A fence longer than any the code has at the start of a line.
fn fence_length(code: &str) -> usize {
    code.lines()
        .map(|line| line.len() - line.trim_start_matches('`').len())
        .filter(|&run| run >= 3)
        .max()
        .map_or(3, |longest| longest + 1)
}

fn write_html(nodes: &[Out], html: &mut String) {
    for node in nodes {
        write_html_of(node, html);
    }
}

fn write_html_of(node: &Out, html: &mut String) {
    match node {
        Out::Text(text) => html.push_str(&escaped(text)),
        Out::InlineCode(code) => html.push_str(&format!("<code>{}</code>", escaped(code))),
        Out::Math(source) => {
            html.push_str(&format!("<p>$$\n{}\n$$</p>\n", escaped(source)));
        }
        Out::Code { language, code } => {
            let class = language
                .as_ref()
                .map(|language| format!(" class=\"language-{}\"", quoted(language)))
                .unwrap_or_default();
            html.push_str(&format!(
                "<pre><code{class}>{}\n</code></pre>\n",
                escaped(code)
            ));
        }
        Out::Picture { url, .. } if url.is_empty() => {}
        Out::Picture { url, alt } => {
            html.push_str(&format!(
                "<img src=\"{}\" alt=\"{}\">",
                quoted(url),
                quoted(alt)
            ));
        }
        Out::Break => html.push_str("<br>\n"),
        Out::Rule => html.push_str("<hr>\n"),
        Out::Table { head, body } => {
            let aligns: Vec<&str> = head.iter().flatten().map(|cell| cell.align).collect();
            html.push_str("<table>\n<thead>\n");
            write_rows(head, "th", &aligns, html);
            html.push_str("</thead>\n<tbody>\n");
            write_rows(body, "td", &aligns, html);
            html.push_str("</tbody>\n</table>\n");
        }
        Out::Element(tag, children) => write_element(tag, children, html),
    }
}

/// Every row has the columns of the header and their alignment.
fn write_rows(rows: &[Vec<Cell>], tag: &str, aligns: &[&str], html: &mut String) {
    for row in rows {
        html.push_str("<tr>\n");
        for (column, align) in aligns.iter().enumerate() {
            html.push_str(&format!("<{tag} style=\"text-align:{align}\">"));
            for node in row.get(column).map_or(&[][..], |cell| &cell.content) {
                if let Out::Math(source) = node {
                    let formula = format!("\n\n$$\n{}\n$$\n\n", escaped(source));
                    html.truncate(html.trim_end_matches(' ').len());
                    html.push_str(&formula.replace('\n', "<br>\n"));
                } else {
                    write_html_of(node, html);
                }
            }
            html.push_str(&format!("</{tag}>\n"));
        }
        html.push_str("</tr>\n");
    }
}

fn write_element(tag: &Tag, children: &[Out], html: &mut String) {
    let mut wrap = |open: &str, close: &str| {
        html.push_str(open);
        write_html(children, html);
        html.push_str(close);
    };
    match tag {
        Tag::Paragraph => write_paragraphs(children, html),
        Tag::Heading(level) => {
            let formula = children.iter().position(is_block);
            let (title, below) = children.split_at(formula.unwrap_or(children.len()));
            let mut text = String::new();
            write_html(title, &mut text);
            html.push_str(&format!("<h{level}>{}</h{level}>\n", text.trim()));
            write_paragraphs(below, html);
        }
        Tag::Quote => wrap("<blockquote>\n", "</blockquote>\n"),
        Tag::Callout => {
            html.push_str("<blockquote>\n");
            let (title, text) = children.split_at(1);
            write_paragraphs(title, html);
            write_html(text, html);
            html.push_str("</blockquote>\n");
        }
        Tag::List => {
            for item in children {
                write_html_of(item, html);
            }
            html.push('\n');
        }
        Tag::Item { marker } => write_item(marker, children, html),
        Tag::Strong => wrap("<strong>", "</strong>"),
        Tag::Emphasis => wrap("<em>", "</em>"),
        Tag::Strikethrough => wrap("<s>", "</s>"),
        Tag::Link {
            url,
            title,
            is_recognized,
        } => {
            if !leads_somewhere(url, *is_recognized) {
                write_html(children, html);
                return;
            }
            let title = title
                .as_ref()
                .map(|title| format!(" title=\"{}\"", quoted(title)))
                .unwrap_or_default();
            wrap(&format!("<a href=\"{}\"{title}>", quoted(url)), "</a>");
        }
    }
}

/// Writes a paragraph. What is a block of its own in there, such as the list below
/// the text of an item, comes after it.
fn write_paragraphs(children: &[Out], html: &mut String) {
    for group in lines_and_blocks(children) {
        if group.iter().any(is_block) {
            write_html(group, html);
            continue;
        }
        let mut text = String::new();
        write_html(group, &mut text);
        let text = text.trim();
        if !text.is_empty() {
            html.push_str(&format!("<p>{text}</p>\n"));
        }
    }
}

/// Takes the blocks out of what is around them, which has no line break beside them.
fn lines_and_blocks(children: &[Out]) -> impl Iterator<Item = &[Out]> {
    let groups = children.chunk_by(|a, b| !is_block(a) && !is_block(b));
    groups.map(|mut group| {
        while let [Out::Break, rest @ ..] | [rest @ .., Out::Break] = group {
            group = rest;
        }
        group
    })
}

fn is_block(node: &Out) -> bool {
    match node {
        Out::Math(_) | Out::Code { .. } | Out::Rule | Out::Table { .. } => true,
        Out::Element(tag, _) => !matches!(
            tag,
            Tag::Strong | Tag::Emphasis | Tag::Strikethrough | Tag::Link { .. }
        ),
        _ => false,
    }
}

/// Writes an item as a line that starts with its marker, which pastes the same
/// everywhere. The lists inside it follow as lines of their own.
fn write_item(marker: &str, children: &[Out], html: &mut String) {
    html.push_str(&format!("<div>{marker} "));
    let mut has_text = false;
    let mut write = |content: &[Out]| {
        for group in lines_and_blocks(content) {
            let mut text = String::new();
            match group {
                [Out::Math(source)] => text = format!("$$\n{}\n$$", escaped(source)),
                [node] if is_block(node) => {
                    write_html_of(node, html);
                    continue;
                }
                _ => write_html(group, &mut text),
            }
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            if std::mem::replace(&mut has_text, true) {
                html.push_str("<br><br>");
            }
            html.push_str(text);
        }
    };
    for group in lines_and_blocks(children) {
        match group {
            [Out::Element(Tag::List, _)] => {}
            [Out::Element(Tag::Paragraph, content)] => write(content),
            _ => write(group),
        }
    }
    html.push_str("</div>");
    for list in children {
        if let Out::Element(Tag::List, items) = list {
            write_html(items, html);
        }
    }
}

/// Whether a link means something where it is pasted. One the app recognized does
/// only when it leads to the web.
fn leads_somewhere(url: &str, is_recognized: bool) -> bool {
    let url = url.trim().to_ascii_lowercase();
    if is_recognized {
        return url.starts_with("http://") || url.starts_with("https://");
    }
    !["javascript:", "vbscript:", "data:"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn quoted(text: &str) -> String {
    escaped(text).replace('"', "&quot;")
}

/// The part of a block's text that is selected.
pub(crate) fn selected_range(selected: SelectedText, block: usize, text: &str) -> Range<usize> {
    let at = |place: TextPosition| match place.block.cmp(&block) {
        std::cmp::Ordering::Less => 0,
        std::cmp::Ordering::Equal => boundary(text, place.offset),
        std::cmp::Ordering::Greater => text.len(),
    };
    let start = selected.start.map_or(0, at);
    start..selected.end.map_or(text.len(), at).max(start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::layout_document;
    use crate::selection::visible_text;
    use serde_json::{json, Value};

    fn blocks(value: Value) -> Vec<AstNode> {
        serde_json::from_value(value).expect("nodes")
    }

    fn text(content: &str) -> Value {
        json!({ "type": "Text", "content": content })
    }

    /// What the Electron app copies, recorded by
    /// `packages/app/gpui/parity/copied-markdown.mjs`.
    #[test]
    fn a_selection_copies_what_electron_copies() {
        let table: Value =
            serde_json::from_str(include_str!("copy_table.json")).expect("a table of copies");
        let mut wrong = Vec::new();
        for chat in table.as_array().expect("chats") {
            for ast in chat["messages"].as_array().expect("messages") {
                let snapshot = snapshot_of(ast);
                let doc = layout_document(&snapshot, Some(600.0), 0.0);
                for copy in chat["copies"].as_array().expect("copies") {
                    let selected = selected(&doc, copy);
                    let copied = copy_selected(&snapshot, &doc, selected, true);
                    let name = format!("{} {}-{}", chat["title"], copy["from"], copy["to"]);
                    let expected = copy["plain"].as_str().expect("text");
                    if copied.plain != expected {
                        wrong.push(format!("{name}\n{}\n--- not\n{expected}", copied.plain));
                    }
                    let expected = normalized(copy["html"].as_str().expect("html"));
                    let html = normalized(&copied.html);
                    if html != expected {
                        wrong.push(format!("{name}\n{html}\n--- not\n{expected}"));
                    }
                    // A browser takes the pieces of a formula apart, has empty lines for a diagram,
                    // and starts with an empty line past the end of a paragraph.
                    let expected = copy["visible"].as_str().expect("text");
                    let expected = expected.trim_start_matches('\n');
                    let visible = visible_text(&doc, selected);
                    let is_drawn = ["Markdown math", "Markdown diagrams"];
                    if visible != expected && !is_drawn.contains(&chat["title"].as_str().unwrap()) {
                        wrong.push(format!("{name}\n{visible:?}\n--- not\n{expected:?}"));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    }

    fn snapshot_of(ast: &Value) -> MarkdownSnapshot {
        // Pictures that load, each at its own URL.
        let url = |name: &str| format!("data:image/png;base64,iVBORw0KGgo=#{name}");
        let named = |name: &str| (url(name), format!("docs/images/{name}"));
        let names = [
            "wide.png",
            "icon.png",
            "badge.svg",
            "drawing.svg",
            "animated.gif",
        ];
        let sources: HashMap<String, String> = names.map(named).into();
        let ast = ast.to_string().replace("docs/images/", &url(""));
        let ast: Value = serde_json::from_str(&ast).expect("a tree");
        let block = json!({ "fontSize": 15.0, "lineHeight": 21.0, "marginBottom": 12.0 });
        let snapshot = json!({
            "ast": ast,
            "style": { "paragraph": block, "list": block, "blockquote": block },
            "desktop": {
                "imageSources": sources,
                "embeds": { "language": "mermaid", "heights": [80, 80, 80] },
            },
        });
        serde_json::from_value(snapshot).expect("a snapshot")
    }

    /// The part between the two texts a copy names.
    fn selected(doc: &LaidOutDocument, copy: &Value) -> SelectedText {
        let blocks = text_blocks(doc);
        let find = |place: &Value, from: TextPosition| {
            let needle = place[0].as_str().expect("text");
            // Spaces at the end of a text are where the next one starts.
            let offset = place[1].as_u64().expect("an offset") as usize;
            let offset: usize = needle.chars().take(offset).map(char::len_utf8).sum();
            blocks
                .iter()
                .enumerate()
                .skip(from.block)
                .find_map(|(block, one)| {
                    let text = one.text?.text.text.as_str();
                    let skipped = if block == from.block { from.offset } else { 0 };
                    let mut places = text.match_indices(needle);
                    let (at, _) = places.find(|(at, _)| at + needle.len() > skipped)?;
                    Some(TextPosition {
                        block,
                        offset: at + offset,
                    })
                })
                .unwrap_or_else(|| panic!("no text {needle:?}"))
        };
        let start = find(&copy["from"], TextPosition::default());
        SelectedText {
            start: Some(start),
            end: Some(find(&copy["to"], start)),
        }
    }

    /// HTML without the white space that does not show.
    fn normalized(html: &str) -> String {
        let html = html.trim_start_matches("<meta charset=\"utf-8\">");
        let mut out = String::new();
        for line in html
            .split('\n')
            .map(str::trim)
            .filter(|line| !line.is_empty())
        {
            out.push_str(line);
            let marker = line.rsplit_once("<div>").map_or("", |(_, marker)| marker);
            let is_marker = marker == "-" || marker.ends_with('.');
            out.push(if is_marker { ' ' } else { '\n' });
        }
        out.replace("\n<", "<")
            .replace(">\n", ">")
            .trim()
            .to_string()
    }

    #[test]
    fn whole_blocks_copy_as_the_markdown_they_came_from() {
        let blocks = blocks(json!([
            { "type": "Paragraph", "children": [
                text("Hi "),
                { "type": "Strong", "children": [text("there")] },
                { "type": "LineBreak" },
                { "type": "Code", "content": "a`b" },
                text(" and "),
                { "type": "Link", "attributes": { "url": "https://a.test", "title": "T" },
                  "children": [text("a link")] },
            ] },
            { "type": "UnorderedList", "children": [
                { "type": "ListItem", "attributes": { "isTask": "true", "taskChecked": "true" },
                  "children": [
                    { "type": "Paragraph", "attributes": { "tight": "true" }, "children": [text("done")] },
                    { "type": "OrderedList", "attributes": { "start": "3" }, "children": [
                        { "type": "ListItem", "children": [text("inner")] }
                    ] }
                  ] },
            ] },
            { "type": "Admonition", "attributes": { "admonitionType": "warning" },
              "children": [{ "type": "Paragraph", "children": [text("Do not deploy.")] }] },
            { "type": "CodeBlock", "attributes": { "language": "sh" }, "content": "echo\n```\n" },
        ]));
        assert_eq!(
            copy_blocks(&blocks, &DesktopOptions::default()).plain,
            "Hi **there**  \n``a`b`` and [a link](https://a.test \"T\")\n\n\
             - [x] done\n    3. inner\n\n> [!WARNING]\n> Do not deploy.\n\n````sh\necho\n```\n````"
        );
    }

    #[test]
    fn a_link_the_app_recognized_copies_as_its_text_and_stays_a_link_to_the_web() {
        let link = |url: &str, label: &str| {
            json!({ "type": "Link", "attributes": { "url": url, "recognizedLink": "true" },
                    "children": [text(label)] })
        };
        let copied = copy_blocks(
            &blocks(json!([{ "type": "Paragraph", "children": [
                link("src/index.ts", "src/index.ts"),
                text(" fixes "),
                link("https://example.test/12", "#12"),
            ] }])),
            &DesktopOptions::default(),
        );
        assert_eq!(copied.plain, "src/index.ts fixes #12");
        assert_eq!(
            copied.html,
            "<p>src/index.ts fixes <a href=\"https://example.test/12\">#12</a></p>\n"
        );
    }

    #[test]
    fn a_link_is_dragged_as_its_own_html() {
        let link = |url: &str, title: &str, children: Value| json!({ "type": "Link", "attributes": { "url": url, "title": title }, "children": children });
        let snapshot = snapshot_of(&json!({ "type": "Document", "children": [
            { "type": "Paragraph", "children": [
                text("See "),
                link("https://example.test/a?b=1&c=2", "Read \"this\"", json!([
                    text("some "), { "type": "Code", "children": [text("code")] }
                ])),
                text(" or "),
                link("mailto:a@example.test", "", json!([text("write")])),
            ] },
        ] }));
        let doc = layout_document(&snapshot, Some(500.0), 0.0);
        let html = |index: usize| link_html(&snapshot, &doc.links[index]);
        assert_eq!(
            html(0),
            "<a href=\"https://example.test/a?b=1&amp;c=2\" title=\"Read &quot;this&quot;\">\
             some <code>code</code></a>"
        );
        assert_eq!(html(1), "<a href=\"mailto:a@example.test\">write</a>");
    }

    #[test]
    fn a_display_formula_inside_a_block_is_on_lines_of_its_own() {
        let formula = json!({ "type": "LatexMathDisplay", "children": [text("a+b")] });
        let line = json!([text("x "), formula, text(" y")]);
        let row = |cell: &Value| {
            let cell = json!({ "type": "TableCell", "children": cell });
            json!({ "type": "TableRow", "children": [cell] })
        };
        let copied = copy_blocks(
            &blocks(json!([
                { "type": "Heading", "attributes": { "level": "3" }, "children": line },
                { "type": "OrderedList", "children": [{ "type": "ListItem", "children": line }] },
                { "type": "Table", "children": [
                    { "type": "TableHead", "children": [row(&json!([text("A")]))] },
                    { "type": "TableBody", "children": [row(&json!([formula]))] },
                ] },
            ])),
            &DesktopOptions::default(),
        );
        assert_eq!(
            copied.plain,
            "### x \n\n$$\na+b\n$$\n\n y\n\n\
             1. x \n\n    $$\n    a+b\n    $$\n\n     y\n\n\
             | A |\n| :-- |\n| <br><br>$$<br>a+b<br>$$<br><br> |"
        );
        assert!(copied
            .html
            .contains("<h3>x</h3>\n<p>$$\na+b\n$$</p>\n<p>y</p>"));
        assert!(copied
            .html
            .contains("<div>1. x<br><br>$$\na+b\n$$<br><br>y</div>"));
        assert!(copied
            .html
            .contains("<br>\n<br>\n$$<br>\na+b<br>\n$$<br>\n<br>\n</td>"));
    }

    #[test]
    fn a_table_cell_stays_on_one_line_and_escapes_its_pipes() {
        let cell = |children: Value| json!({ "type": "TableHeaderCell", "children": children });
        let row = |cells: Value| json!({ "type": "TableRow", "children": cells });
        let copied = copy_blocks(
            &blocks(json!([{ "type": "Table", "children": [
                { "type": "TableHead", "children": [row(json!([
                    cell(json!([text("Name"), { "type": "LineBreak" }, text("label")])),
                    cell(json!([text("a | b")])),
                ]))] },
                { "type": "TableBody", "children": [row(json!([
                    cell(json!([])),
                    cell(json!([text("<br> stays")])),
                ]))] },
            ] }])),
            &DesktopOptions::default(),
        );
        assert_eq!(
            copied.plain,
            "| Name<br>label | a \\| b |\n| :-- | :-- |\n|  | <br> stays |"
        );
        assert!(
            copied.html.contains(">Name<br>\nlabel</th>"),
            "{}",
            copied.html
        );
        assert!(copied.html.contains(">&lt;br&gt; stays</td>"));
    }

    #[test]
    fn an_image_copies_what_the_message_named() {
        let options = DesktopOptions {
            image_sources: HashMap::from([(
                "file:///tmp/preview.png".to_string(),
                "assets/chart.png".to_string(),
            )]),
            ..Default::default()
        };
        let image = json!([{ "type": "Paragraph", "children": [
            { "type": "Image", "attributes": { "url": "file:///tmp/preview.png", "alt": "chart" } },
        ] }]);
        assert_eq!(
            copy_blocks(&blocks(image), &options).plain,
            "![chart](assets/chart.png)"
        );
    }
}
