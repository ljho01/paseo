//! What the pointer does to a Markdown view: presses, hover, menus and how far
//! each table, formula and code block is scrolled sideways.

use crate::inline::{AtomKind, InlineLayout, Rect};
use crate::layout::{
    CellPart, ControlBlock, ControlBlockKind, LaidOutDocument, LaidOutItem, LaidOutPicture, Link,
};
use crate::parts::Stop;
use gpui::{Pixels, Point, ScrollHandle};
use react_native_gpui::extensions::input::{
    ButtonSet, CursorStyle, InputContext, InputSpec, MouseEvent, Propagation,
};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Mutex;

struct ScrollEntry {
    handle: ScrollHandle,
    generation: u64,
}

thread_local! {
    static NEXT_SCROLL_GENERATION: Cell<u64> = const { Cell::new(1) };
    static SCROLLS: RefCell<HashMap<(i32, usize), ScrollEntry>> = RefCell::new(HashMap::new());
}

/// Remove a scroll handle of a table, formula or code block when its mounted GPUI
/// element unmounts, ignoring stale cleanups if the same `(tag, item_idx)` was
/// re-mounted in a newer generation.
pub fn release_scroll(tag: i32, item_idx: usize, generation: u64) {
    SCROLLS.with(|scrolls| {
        let mut map = scrolls.borrow_mut();
        if map
            .get(&(tag, item_idx))
            .is_some_and(|entry| entry.generation == generation)
        {
            map.remove(&(tag, item_idx));
        }
    });
}

const CLICK_DRAG_THRESHOLD_PX: f32 = 6.0;

#[derive(Clone, Debug, PartialEq)]
pub enum PressTarget {
    Link {
        url: String,
        source_type: &'static str,
    },
    Task {
        index: i32,
        checked: bool,
        text: String,
    },
    Image {
        url: String,
        alt_text: String,
    },
    Code {
        code: String,
        language: String,
    },
}

impl PressTarget {
    /// What JavaScript is told of the press.
    pub fn report(self) -> Report {
        match self {
            Self::Link { url, source_type } => (
                "topLinkPress",
                json!({ "url": url, "sourceType": source_type }),
            ),
            Self::Task {
                index,
                checked,
                text,
            } => (
                "topTaskListItemPress",
                json!({ "index": index, "checked": checked, "text": text }),
            ),
            Self::Image { url, alt_text } => {
                ("topImagePress", json!({ "url": url, "altText": alt_text }))
            }
            Self::Code { code, language } => (
                "topCodeBlockPress",
                json!({ "code": code, "language": language }),
            ),
        }
    }
}

#[derive(Clone, Debug)]
struct PendingPress {
    start_x: f32,
    start_y: f32,
    target: PressTarget,
}

/// What JavaScript was last told is under the pointer of a view.
#[derive(Clone, Debug, Default, PartialEq)]
struct Hover {
    content_hash: u64,
    width: f32,
    link: Option<u32>,
    /// The link has the focus, and not the pointer.
    is_focused: bool,
    /// The block whose control has the focus.
    focused_block: Option<usize>,
    /// Indexes of the blocks that show their control.
    blocks: Vec<usize>,
    /// How many blocks JavaScript draws over, pointer or not.
    embeds: usize,
}

/// An event for JavaScript.
pub type Report = (&'static str, Value);

#[derive(Default)]
pub struct InteractionState {
    pending: Mutex<HashMap<i32, PendingPress>>,
    hovers: Mutex<HashMap<i32, Hover>>,
    /// What the keyboard moved the focus to, in the view that has it.
    focused: Mutex<Option<(i32, Stop)>>,
}

/// A place on a document that does something.
enum Hit {
    Link(u32),
    Task(usize),
    Image { url: String, alt_text: String },
    Code(usize),
}

impl Hit {
    fn link(&self) -> Option<u32> {
        match self {
            Self::Link(link) => Some(*link),
            _ => None,
        }
    }
}

fn hit_text(text: &InlineLayout, x: f32, y: f32) -> Option<Hit> {
    if y < 0.0 || y >= text.height {
        return None;
    }
    if let Some(link) = text.link_at(x, y) {
        return Some(Hit::Link(link));
    }
    text.atoms()
        .filter(|(_, rect)| rect.contains(x, y))
        .find_map(|(atom, rect)| match &atom.kind {
            AtomKind::Image {
                url,
                alt_text,
                pressable: true,
                ..
            } => Some(Hit::Image {
                url: url.clone(),
                alt_text: alt_text.clone(),
            }),
            AtomKind::Checkbox(task) => crate::layout::checkbox_box(rect)
                .contains(x, y)
                .then_some(Hit::Task(*task)),
            _ => None,
        })
}

fn hit_picture(picture: &LaidOutPicture, x: f32, y: f32) -> Option<Hit> {
    if !picture.rect.contains(x, y) {
        return None;
    }
    if let Some(link) = picture.link {
        return Some(Hit::Link(link));
    }
    picture.pressable.then(|| Hit::Image {
        url: picture.url.clone(),
        alt_text: picture.alt_text.clone(),
    })
}

fn hit(doc: &LaidOutDocument, x: f32, y: f32, scroll_x: &dyn Fn(usize) -> f32) -> Option<Hit> {
    content_at(doc, x, y, scroll_x, hit_text, hit_picture).or_else(|| {
        let mut items = doc.items.iter().enumerate();
        items.find_map(|(index, item)| match item {
            LaidOutItem::Video(video) => video.rect.contains(x, y).then_some(Hit::Link(video.link)),
            LaidOutItem::Code(code) => {
                (doc.presses_code && code.frame.rect.contains(x, y)).then_some(Hit::Code(index))
            }
            _ => None,
        })
    })
}

/// What `in_text` or `in_picture` finds at a point of the document. Each is given
/// the point in the space its layout or picture is placed in.
fn content_at<'a, T>(
    doc: &'a LaidOutDocument,
    x: f32,
    y: f32,
    scroll_x: &dyn Fn(usize) -> f32,
    in_text: impl Fn(&'a InlineLayout, f32, f32) -> Option<T>,
    in_picture: impl Fn(&'a LaidOutPicture, f32, f32) -> Option<T>,
) -> Option<T> {
    let mut items = doc.items.iter().enumerate();
    items.find_map(|(index, item)| match item {
        LaidOutItem::Text(text) => in_text(&text.text, x - text.x, y - text.y),
        LaidOutItem::Picture(picture) => in_picture(picture, x, y),
        LaidOutItem::Table(table) => {
            if !table.rect.contains(x, y) {
                return None;
            }
            let (x, y) = (x - table.rect.x + scroll_x(index), y - table.rect.y);
            let cell = table.cells.iter().find(|cell| cell.rect.contains(x, y))?;
            cell.parts.iter().find_map(|part| match part {
                CellPart::Text {
                    x: left,
                    y: top,
                    text,
                } => in_text(text, x - left, y - top),
                CellPart::Picture(picture) => in_picture(picture, x, y),
                CellPart::Formula(_) => None,
            })
        }
        _ => None,
    })
}

/// What a picture at a point is, whether or not a press opens it.
#[derive(Debug, PartialEq)]
pub struct ShownPicture<'a> {
    pub url: &'a str,
    pub title: Option<&'a str>,
}

pub fn picture_at<'a>(
    doc: &'a LaidOutDocument,
    x: f32,
    y: f32,
    scroll_x: &dyn Fn(usize) -> f32,
) -> Option<ShownPicture<'a>> {
    let in_text = |text: &'a InlineLayout, x: f32, y: f32| {
        let mut atoms = text.atoms().filter(|(_, rect)| rect.contains(x, y));
        atoms.find_map(|(atom, _)| match &atom.kind {
            AtomKind::Image { url, title, .. } => Some(ShownPicture {
                url,
                title: title.as_deref(),
            }),
            _ => None,
        })
    };
    let in_picture = |picture: &'a LaidOutPicture, x: f32, y: f32| {
        let is_drawn = picture.source.is_some() && picture.rect.contains(x, y);
        is_drawn.then(|| ShownPicture {
            url: &picture.url,
            title: picture.title.as_deref(),
        })
    };
    content_at(doc, x, y, scroll_x, in_text, in_picture)
}

pub fn press_target(
    doc: &LaidOutDocument,
    x: f32,
    y: f32,
    scroll_x: &dyn Fn(usize) -> f32,
) -> Option<PressTarget> {
    Some(match hit(doc, x, y, scroll_x)? {
        Hit::Link(link) => link_press(doc, link)?,
        Hit::Task(task) => task_press(doc, task)?,
        Hit::Image { url, alt_text } => PressTarget::Image { url, alt_text },
        Hit::Code(item) => match &doc.items[item] {
            LaidOutItem::Code(code) => PressTarget::Code {
                code: code.code.clone(),
                language: code.language.clone(),
            },
            _ => return None,
        },
    })
}

pub(crate) fn link_press(doc: &LaidOutDocument, link: u32) -> Option<PressTarget> {
    let link = doc.links.get(link as usize)?;
    Some(PressTarget::Link {
        url: link.url.clone(),
        source_type: link.source_type,
    })
}

pub(crate) fn task_press(doc: &LaidOutDocument, task: usize) -> Option<PressTarget> {
    let task = doc.tasks.get(task).filter(|_| doc.toggles_tasks)?;
    Some(PressTarget::Task {
        index: task.index,
        checked: !task.checked,
        text: task.text.clone(),
    })
}

/// The box around a link, in the document, wherever its text wraps. A video is no link in a
/// browser.
fn link_bounds(doc: &LaidOutDocument, link: u32, scroll_x: &dyn Fn(usize) -> f32) -> Option<Rect> {
    let mut bounds: Option<Rect> = None;
    let mut cover = |rect: Rect| {
        bounds = Some(match bounds {
            None => rect,
            Some(seen) => {
                let (x, y) = (seen.x.min(rect.x), seen.y.min(rect.y));
                Rect {
                    x,
                    y,
                    width: seen.right().max(rect.right()) - x,
                    height: seen.bottom().max(rect.bottom()) - y,
                }
            }
        });
    };
    let mut cover_text = |text: &InlineLayout, x: f32, y: f32| {
        for rect in text.link_rects(link) {
            cover(rect.moved(x, y));
        }
    };
    for (index, item) in doc.items.iter().enumerate() {
        match item {
            LaidOutItem::Text(text) => cover_text(&text.text, text.x, text.y),
            LaidOutItem::Picture(picture) if picture.link == Some(link) => {
                return Some(picture.rect);
            }
            LaidOutItem::Table(table) => {
                let left = table.rect.x - scroll_x(index);
                for part in table.cells.iter().flat_map(|cell| &cell.parts) {
                    match part {
                        CellPart::Text { x, y, text } => {
                            cover_text(text, left + x, table.rect.y + y);
                        }
                        CellPart::Picture(picture) if picture.link == Some(link) => {
                            return Some(picture.rect.moved(left, table.rect.y));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    bounds
}

impl InteractionState {
    pub fn input_spec(doc: Option<&LaidOutDocument>) -> InputSpec {
        let selectable = doc.is_some_and(|doc| doc.selectable);
        InputSpec {
            mouse_buttons: ButtonSet::all(),
            drag: selectable,
            context_menu: doc.is_some_and(|doc| !doc.links.is_empty()),
            cursor: selectable.then_some(CursorStyle::Text),
            ..Default::default()
        }
    }

    /// Records what the pointer of a view is over, `None` once it left, and
    /// returns what JavaScript has to be told. The document may have changed
    /// under a pointer that did not move.
    pub fn hover(
        &self,
        tag: i32,
        doc: &LaidOutDocument,
        pointer: Option<(f32, f32)>,
    ) -> Vec<Report> {
        let scroll_x = |item| self.scroll_x(tag, item);
        let focused = self.focused(tag);
        let pointed = pointer
            .and_then(|(x, y)| hit(doc, x, y, &scroll_x))
            .and_then(|hit| hit.link());
        let link = pointed.or(match focused {
            Some(Stop::Link(link)) => Some(link),
            _ => None,
        });
        let is_focused = link.is_some() && pointed.is_none();
        let focused_block = match focused {
            Some(Stop::Block(block)) => Some(block as usize),
            _ => None,
        };
        let blocks = (0..doc.blocks.len())
            .filter(|&index| {
                doc.shows_all_controls
                    || focused_block == Some(index)
                    || pointer.is_some_and(|(x, y)| doc.blocks[index].rect.contains(x, y))
            })
            .collect();
        let hover = Hover {
            content_hash: doc.content_hash,
            width: doc.width,
            link,
            is_focused,
            focused_block,
            blocks,
            embeds: doc.embeds.len(),
        };
        let mut hovers = self.hovers.lock().unwrap_or_else(|e| e.into_inner());
        let has_blocks = |hover: &Hover| !hover.blocks.is_empty() || hover.embeds > 0;
        let is_empty = |hover: &Hover| hover.link.is_none() && !has_blocks(hover);
        let before = hovers.get(&tag).cloned().unwrap_or_default();
        if before == hover || is_empty(&before) && is_empty(&hover) {
            return Vec::new();
        }
        let is_same_text = before.content_hash == hover.content_hash && before.width == hover.width;
        let mut reports = Vec::new();
        if before.link != hover.link || hover.link.is_some() && !is_same_text {
            let report = link_report(doc, hover.link, is_focused, &scroll_x);
            reports.push(("topLinkHover", report));
        }
        if before.blocks != hover.blocks
            || before.focused_block != hover.focused_block
            || before.embeds != hover.embeds
            || has_blocks(&hover) && !is_same_text
        {
            reports.push(("topBlockHover", block_report(doc, &hover)));
        }
        if is_empty(&hover) {
            hovers.remove(&tag);
        } else {
            hovers.insert(tag, hover);
        }
        reports
    }

    /// Records which part of a view the keyboard moved the focus to.
    pub(crate) fn focus(&self, tag: i32, stop: Option<Stop>) {
        let mut focused = self.focused.lock().unwrap_or_else(|e| e.into_inner());
        match stop {
            Some(stop) => *focused = Some((tag, stop)),
            None if focused.is_some_and(|(view, _)| view == tag) => *focused = None,
            None => {}
        }
    }

    fn focused(&self, tag: i32) -> Option<Stop> {
        let focused = self.focused.lock().unwrap_or_else(|e| e.into_inner());
        focused
            .filter(|(view, _)| *view == tag)
            .map(|(_, stop)| stop)
    }

    /// The link under the pointer of a view.
    pub fn hovered_link(&self, tag: i32, doc: &LaidOutDocument) -> Option<u32> {
        let hovers = self.hovers.lock().unwrap_or_else(|e| e.into_inner());
        let hover = hovers.get(&tag).filter(|hover| !hover.is_focused)?;
        (hover.content_hash == doc.content_hash)
            .then_some(hover.link)
            .flatten()
    }

    /// Forgets the views that are gone.
    pub fn retain(&self, is_mounted: impl Fn(i32) -> bool) {
        let mut hovers = self.hovers.lock().unwrap_or_else(|e| e.into_inner());
        hovers.retain(|tag, _| is_mounted(*tag));
    }

    /// What JavaScript is told to open the menu of the link under the pointer.
    /// `local` is the pointer in the view's own box, which the links are laid out
    /// in; `position` is the same pointer in the window, where a menu opens.
    pub fn link_menu(
        &self,
        tag: i32,
        doc: &LaidOutDocument,
        local: Point<Pixels>,
        position: Point<Pixels>,
    ) -> Option<Value> {
        let link = self.link_at(tag, doc, local)?;
        Some(json!({
            "url": link.url,
            "sourceType": link.source_type,
            "pageX": f32::from(position.x),
            "pageY": f32::from(position.y),
        }))
    }

    /// The link at a point of the view.
    pub fn link_at<'a>(
        &self,
        tag: i32,
        doc: &'a LaidOutDocument,
        local: Point<Pixels>,
    ) -> Option<&'a Link> {
        let scroll_x = |item| self.scroll_x(tag, item);
        let link = hit(doc, f32::from(local.x), f32::from(local.y), &scroll_x)?.link()?;
        doc.links.get(link as usize)
    }

    /// Forgets a press that turned into a drag, so releasing it does not also
    /// follow the link underneath.
    pub fn cancel_press(&self, tag: i32) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&tag);
    }

    pub fn acquire_scroll(&self, tag: i32, item_idx: usize) -> (ScrollHandle, u64) {
        SCROLLS.with(|scrolls| {
            let mut map = scrolls.borrow_mut();
            if let Some(existing) = map.get(&(tag, item_idx)) {
                return (existing.handle.clone(), existing.generation);
            }
            let generation = NEXT_SCROLL_GENERATION.with(|next| {
                let current = next.get();
                next.set(current.wrapping_add(1).max(1));
                current
            });
            let handle = ScrollHandle::new();
            map.insert(
                (tag, item_idx),
                ScrollEntry {
                    handle: handle.clone(),
                    generation,
                },
            );
            (handle, generation)
        })
    }

    pub fn scroll_x(&self, tag: i32, item_idx: usize) -> f32 {
        SCROLLS.with(|scrolls| {
            scrolls
                .borrow()
                .get(&(tag, item_idx))
                .map(|entry| -f32::from(entry.handle.offset().x))
                .unwrap_or(0.0)
        })
    }

    /// How far each table of a view is scrolled that is.
    pub(crate) fn scrolled(&self, tag: i32) -> Vec<(usize, f32)> {
        let mut items: Vec<usize> = SCROLLS.with(|scrolls| {
            let scrolls = scrolls.borrow();
            let of_view = scrolls.keys().filter(|(view, _)| *view == tag);
            of_view.map(|(_, item)| *item).collect()
        });
        items.sort_unstable();
        let scrolled = items.iter().map(|item| (*item, self.scroll_x(tag, *item)));
        scrolled.filter(|(_, x)| *x != 0.0).collect()
    }

    pub fn on_mouse_down(
        &self,
        tag: i32,
        doc: &LaidOutDocument,
        event: &MouseEvent,
    ) -> Propagation {
        if (event.buttons & 1) == 0 {
            return Propagation::Continue;
        }
        let x = f32::from(event.local.x);
        let y = f32::from(event.local.y);
        let Some(target) = press_target(doc, x, y, &|item| self.scroll_x(tag, item)) else {
            return Propagation::Continue;
        };
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.insert(
            tag,
            PendingPress {
                start_x: x,
                start_y: y,
                target,
            },
        );
        Propagation::Stop
    }

    pub fn on_mouse_up(
        &self,
        tag: i32,
        doc: &LaidOutDocument,
        event: &MouseEvent,
        cx: &mut InputContext<'_>,
    ) -> Propagation {
        let pending = {
            let mut map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(&tag)
        };
        let Some(press) = pending else {
            return Propagation::Continue;
        };
        let x = f32::from(event.local.x);
        let y = f32::from(event.local.y);
        let dx = x - press.start_x;
        let dy = y - press.start_y;
        if dx * dx + dy * dy > CLICK_DRAG_THRESHOLD_PX * CLICK_DRAG_THRESHOLD_PX {
            return Propagation::Stop;
        }
        let Some(released_target) = press_target(doc, x, y, &|item| self.scroll_x(tag, item))
        else {
            return Propagation::Stop;
        };
        if released_target != press.target {
            return Propagation::Stop;
        }

        let (name, payload) = press.target.report();
        cx.dispatch_event(name, &payload);
        Propagation::Stop
    }
}

fn link_report(
    doc: &LaidOutDocument,
    link: Option<u32>,
    is_focused: bool,
    scroll_x: &dyn Fn(usize) -> f32,
) -> Value {
    let shown = link.and_then(|index| {
        let bounds = link_bounds(doc, index, scroll_x)?;
        Some((doc.links.get(index as usize)?, bounds))
    });
    let Some((link, bounds)) = shown else {
        return json!({ "link": null });
    };
    json!({ "link": {
        "url": link.url,
        "sourceType": link.source_type,
        "title": link.title,
        "text": link.text,
        "x": bounds.x,
        "y": bounds.y,
        "width": bounds.width,
        "height": bounds.height,
        "focused": is_focused,
    } })
}

fn block_report(doc: &LaidOutDocument, hover: &Hover) -> Value {
    let blocks = hover.blocks.iter().map(|&index| {
        let mut block = block_json(index, &doc.blocks[index]);
        block["focused"] = json!(hover.focused_block == Some(index));
        block
    });
    let embeds = doc.embeds.iter().enumerate();
    let embeds = embeds.filter_map(|(index, &item)| match &doc.items[item] {
        LaidOutItem::Embed(embed) => Some(box_json(index, "embed", embed.rect, &embed.code)),
        LaidOutItem::Code(code) => Some(box_json(index, "embed", code.frame.rect, &code.code)),
        _ => None,
    });
    json!({ "blocks": blocks.chain(embeds).collect::<Vec<_>>() })
}

fn block_json(index: usize, block: &ControlBlock) -> Value {
    let kind = match block.kind {
        ControlBlockKind::Code => "code",
        ControlBlockKind::Quote => "quote",
    };
    let mut json = box_json(index, kind, block.rect, &block.text);
    json["html"] = json!(block.html);
    json
}

fn box_json(index: usize, kind: &str, rect: Rect, text: &str) -> Value {
    json!({
        "id": index,
        "kind": kind,
        "text": text,
        "html": "",
        "x": rect.x,
        "y": rect.y,
        "width": rect.width,
        "height": rect.height,
    })
}

/// A press on the control of a block, for JavaScript to do what it is for.
pub(crate) fn block_press(doc: &LaidOutDocument, index: usize) -> Option<Report> {
    let block = doc.blocks.get(index)?;
    Some(("topBlockPress", block_json(index, block)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::layout_document;
    use crate::model::MarkdownSnapshot;
    use gpui::{point, px};

    fn document(children: Value, extra: Value) -> LaidOutDocument {
        // Without fonts a character is 10 wide.
        let block = json!({ "fontSize": 20.0, "lineHeight": 20.0 });
        let mut snapshot = json!({
            "ast": { "type": "Document", "children": children },
            "contentHash": 1,
            "selectable": true,
            "style": { "paragraph": block, "list": block, "table": block, "codeBlock": block },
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

    fn link(url: &str, content: &str) -> Value {
        json!({ "type": "Link", "attributes": { "url": url }, "children": [text(content)] })
    }

    /// "abcd" and then a link over columns 4 to 8.
    fn linked_document(selectable: bool) -> LaidOutDocument {
        document(
            json!([{ "type": "Paragraph", "children": [
                text("abcd"), link("https://example.com", "link")
            ] }]),
            json!({ "selectable": selectable }),
        )
    }

    /// A table of three cells, wider than its box, with a link in the last one.
    fn table_document() -> LaidOutDocument {
        let cell = |child: Value| json!({ "type": "TableCell", "children": [child] });
        document(
            json!([{ "type": "Table", "children": [{ "type": "TableBody", "children": [
                { "type": "TableRow", "children": [
                    cell(text("wwwwwwwwwwwwwwwwwwww")),
                    cell(text("wwwwwwwwwwwwwwwwwwww")),
                    cell(text("abcd")),
                ] },
                { "type": "TableRow", "children": [
                    cell(text("a")), cell(text("b")), cell(link("src/app.ts", "l")),
                ] },
            ] }] }]),
            json!({}),
        )
    }

    fn example_link(url: &str) -> PressTarget {
        PressTarget::Link {
            url: url.to_string(),
            source_type: "markdown",
        }
    }

    #[test]
    fn a_press_finds_the_link_only_on_its_text() {
        let doc = linked_document(true);
        let target = |x, y| press_target(&doc, x, y, &|_| 0.0);
        assert_eq!(
            target(60.0, 10.0),
            Some(example_link("https://example.com"))
        );
        assert_eq!(target(10.0, 10.0), None);
        assert_eq!(target(90.0, 10.0), None);
        assert_eq!(target(60.0, 40.0), None);
    }

    #[test]
    fn a_link_in_a_table_is_found_where_the_table_is_scrolled_to() {
        let doc = table_document();
        let LaidOutItem::Table(table) = &doc.items[0] else {
            panic!("a table");
        };
        assert!(table.scrolls());
        let x = table.cells[5].rect.x + 5.0;
        let y = table.cells[5].rect.y + 10.0;
        let end = table.content_width - table.rect.width;
        // Past the right edge there is nothing to press.
        assert_eq!(press_target(&doc, x, y, &|_| 0.0), None);
        assert_eq!(
            press_target(&doc, x - end, y, &|_| end),
            Some(example_link("src/app.ts"))
        );
    }

    #[test]
    fn right_click_on_a_link_asks_javascript_for_its_menu() {
        let state = InteractionState::default();
        // The view is nested and scrolled, so the two points are unrelated.
        let local = point(px(60.0), px(10.0));
        let position = point(px(400.0), px(101.0));

        for selectable in [true, false] {
            assert_eq!(
                state.link_menu(1, &linked_document(selectable), local, position),
                Some(json!({
                    "url": "https://example.com",
                    "sourceType": "markdown",
                    "pageX": 400.0,
                    "pageY": 101.0,
                }))
            );
        }
    }

    #[test]
    fn right_click_off_a_link_is_left_to_the_text() {
        let state = InteractionState::default();
        let local = point(px(10.0), px(60.0));
        // Over the link in window coordinates, which must not count.
        let position = point(px(60.0), px(10.0));
        for selectable in [true, false] {
            let document = linked_document(selectable);
            assert_eq!(state.link_menu(2, &document, local, position), None);
        }
    }

    #[test]
    fn every_picture_that_is_drawn_is_found_with_its_title() {
        let image = |name: &str, title: &str| {
            let url = format!("https://example.com/{name}.png");
            json!({ "type": "Image", "attributes": { "url": url, "title": title } })
        };
        let missing = json!({ "type": "Image", "attributes": { "url": "missing.png" } });
        let paragraph =
            |children: Vec<serde_json::Value>| json!({ "type": "Paragraph", "children": children });
        let doc = document(
            json!([
                paragraph(vec![text("text "), image("inline", "A title")]),
                paragraph(vec![image("block", "")]),
                paragraph(vec![missing]),
            ]),
            json!({}),
        );
        let mut found = Vec::new();
        for y in 0..doc.height as i32 {
            let across = (0..100).filter_map(|x| picture_at(&doc, x as f32, y as f32, &|_| 0.0));
            found.extend(across.map(|picture| (picture.url, picture.title)));
        }
        found.dedup();
        assert_eq!(
            found,
            [
                ("https://example.com/inline.png", Some("A title")),
                ("https://example.com/block.png", None),
            ]
        );
        assert_eq!(picture_at(&doc, 0.0, 5.0, &|_| 0.0), None);
    }

    #[test]
    fn views_with_links_ask_for_context_menus_even_when_not_selectable() {
        let asks = |doc: &LaidOutDocument| InteractionState::input_spec(Some(doc)).context_menu;

        assert!(asks(&linked_document(false)));
        assert!(asks(&table_document()));
        assert!(!asks(&LaidOutDocument::default()));
    }

    #[test]
    fn a_task_toggles_only_where_the_app_asked_for_it() {
        let task = json!([{ "type": "UnorderedList", "children": [
            { "type": "ListItem", "attributes": { "isTask": "true", "taskChecked": "true" },
              "children": [{ "type": "Paragraph", "children": [text("done")] }] },
        ] }]);
        let press = |toggles: bool| {
            let options = json!({
                "enableTaskListItemToggle": toggles,
                "style": { "list": { "fontSize": 20.0 }, "taskList": { "checkboxSize": 14.0 } },
            });
            press_target(&document(task.clone(), options), 10.0, 12.0, &|_| 0.0)
        };
        assert_eq!(press(false), None);
        assert_eq!(
            press(true),
            Some(PressTarget::Task {
                index: 0,
                checked: false,
                text: "done".to_string(),
            })
        );
    }

    #[test]
    fn a_linked_picture_is_reported_with_its_box() {
        let picture = json!({ "type": "Link", "attributes": { "url": "https://a.b" },
            "children": [{ "type": "Image", "attributes": { "url": "https://a.b/c.png" } }] });
        let row = |child: &Value| {
            let cell = json!({ "type": "TableCell", "children": [child] });
            json!({ "type": "TableRow", "children": [cell] })
        };
        let body = json!({ "type": "TableBody", "children": [row(&picture), row(&text("abc"))] });
        let video = json!({ "type": "Video", "attributes": { "url": "https://a.b/c.mp4" } });
        let doc = document(
            json!([
                { "type": "Paragraph", "children": [picture] },
                { "type": "Table", "children": [body] },
                video,
            ]),
            json!({}),
        );
        let state = InteractionState::default();
        let boxed = |x: f32, y: f32| state.hover(1, &doc, Some((x, y)))[0].1["link"].clone();
        let shown: Vec<Rect> = doc
            .items
            .iter()
            .filter_map(|item| match item {
                LaidOutItem::Picture(picture) => Some(picture.rect),
                LaidOutItem::Video(video) => Some(video.rect),
                LaidOutItem::Table(table) => match &table.cells[0].parts[0] {
                    CellPart::Picture(picture) => {
                        Some(picture.rect.moved(table.rect.x, table.rect.y))
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect();
        for rect in &shown[..2] {
            let link = boxed(rect.x + 1.0, rect.y + 1.0);
            assert_eq!((&link["x"], &link["y"]), (&json!(rect.x), &json!(rect.y)));
            assert_eq!(link["height"], json!(rect.height));
        }
        assert_eq!(boxed(shown[2].x + 1.0, shown[2].y + 1.0), Value::Null);
    }

    #[test]
    fn what_is_drawn_over_a_document_is_reported_without_a_pointer() {
        let code = |language: &str| json!({ "type": "CodeBlock", "content": "a\n", "attributes": { "language": language } });
        let quote = json!({ "type": "Blockquote", "children": [code("Mermaid title")] });
        let embeds = json!({ "language": "mermaid", "heights": [70, null] });
        let doc = document(
            json!([code("ts"), quote, code("mermaid")]),
            json!({ "desktop": { "embeds": embeds } }),
        );
        let state = InteractionState::default();
        let reports = state.hover(1, &doc, None);
        let (name, report) = &reports[0];
        assert_eq!(*name, "topBlockHover");
        let blocks = report["blocks"].as_array().unwrap();
        let shown = blocks
            .iter()
            .map(|block| (&block["kind"], &block["id"], &block["text"]));
        assert_eq!(
            json!(shown.collect::<Vec<_>>()),
            json!([["embed", 0, "a"], ["embed", 1, "a"]])
        );
        assert_eq!(blocks[0]["height"], 70.0);
        let bottom =
            |block: &Value| block["y"].as_f64().unwrap() + block["height"].as_f64().unwrap();
        assert!(blocks[1]["y"].as_f64().unwrap() >= bottom(&blocks[0]));
        assert_eq!(bottom(&blocks[1]) as f32, doc.height);
        // Only the code that shows has a control.
        let controls: Vec<&str> = doc.blocks.iter().map(|block| block.text.as_str()).collect();
        assert_eq!(controls, ["a", "```Mermaid\na\n```", "a"]);
        assert!(state.hover(1, &doc, None).is_empty());
    }

    #[test]
    fn hover_reports_a_link_once_and_its_end() {
        let state = InteractionState::default();
        let doc = linked_document(true);
        let names = |reports: Vec<Report>| -> Vec<&str> {
            reports.into_iter().map(|(name, _)| name).collect()
        };
        let reports = state.hover(1, &doc, Some((60.0, 10.0)));
        assert_eq!(reports[0].1["link"]["url"], "https://example.com");
        assert_eq!(reports[0].1["link"]["x"], 40.0);
        assert_eq!(reports[0].1["link"]["width"], 40.0);
        assert_eq!(state.hovered_link(1, &doc), Some(0));

        assert!(names(state.hover(1, &doc, Some((62.0, 10.0)))).is_empty());
        let reports = state.hover(1, &doc, None);
        assert_eq!(reports, [("topLinkHover", json!({ "link": null }))]);
        assert_eq!(state.hovered_link(1, &doc), None);
        assert!(names(state.hover(1, &doc, None)).is_empty());
    }

    #[test]
    fn hover_reports_every_block_around_the_pointer() {
        let state = InteractionState::default();
        let quoted = json!([{ "type": "Blockquote", "children": [
            { "type": "Paragraph", "children": [text("ab")] },
            { "type": "CodeBlock", "content": "let a;\n" },
        ] }]);
        let doc = document(quoted.clone(), json!({}));
        let kinds = |reports: &[Report]| -> Vec<String> {
            let blocks = reports[0].1["blocks"].as_array().expect("blocks");
            let kind = |block: &Value| block["kind"].as_str().expect("a kind").to_string();
            blocks.iter().map(kind).collect()
        };
        let code = doc.blocks[1].rect;
        let reports = state.hover(1, &doc, Some((code.x + 1.0, code.y + 1.0)));
        assert_eq!(kinds(&reports), ["quote", "code"]);
        assert_eq!(reports[0].1["blocks"][1]["text"], "let a;");
        assert_eq!(kinds(&state.hover(1, &doc, Some((1.0, 1.0)))), ["quote"]);

        // Where nothing hovers every block keeps its control.
        let doc = document(quoted, json!({ "desktop": { "allBlocks": true } }));
        assert_eq!(kinds(&state.hover(2, &doc, None)), ["quote", "code"]);
        assert!(state.hover(2, &doc, None).is_empty());
    }

    #[test]
    fn release_scroll_clears_matching_generation_only() {
        let state = InteractionState::default();
        let (_, gen1) = state.acquire_scroll(77, 0);
        let (_, reused_gen) = state.acquire_scroll(77, 0);
        assert_eq!(gen1, reused_gen);

        release_scroll(77, 0, gen1.wrapping_add(1));
        assert!(SCROLLS.with(|s| s.borrow().contains_key(&(77, 0))));

        release_scroll(77, 0, gen1);
        assert!(!SCROLLS.with(|s| s.borrow().contains_key(&(77, 0))));
    }
}
