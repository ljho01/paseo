mod admonition;
mod builder;
mod cache;
mod copy;
mod document_cache;
mod find;
pub mod image_source;
pub mod inline;
pub mod interaction;
pub mod layout;
mod line_break;
pub mod math;
pub mod model;
mod parts;
pub mod render;
pub mod selection;
mod table;

use crate::document_cache::{layout_key, Document, DocumentCache, LayoutKey};
use crate::find::FindState;
use crate::interaction::{
    block_press, link_press, picture_at, task_press, InteractionState, PressTarget, ShownPicture,
};
use crate::layout::LaidOutDocument;
use crate::model::MarkdownSnapshot;
use crate::parts::{document_parts, DocumentParts, Stop};
use crate::selection::{highlights, DocumentText, Highlights};
use gpui::{AnyElement, App, Pixels, Point, Window};
use react_native_gpui::extensions::input::{
    ContextMenuTrigger, DragPhase, InputContext, InputSpec, MouseEvent, Propagation,
};
use react_native_gpui::extensions::selection::{DraggedLink, SelectableText, SelectedText};
use react_native_gpui::extensions::{
    register_component_renderer, ComponentNode, ComponentRenderer, Part, PartsWanted, StoreHandle,
};
use react_native_gpui::host_component::scroll_bar_room;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
#[cfg(not(test))]
use std::ffi::c_char;
use std::ffi::CStr;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

#[cfg(not(test))]
type MeasureFn = extern "C" fn(*const c_char, u64, i32, f32, f32, f32, f32, *mut f32, *mut f32);

#[cfg(not(test))]
extern "C" {
    fn rn_gpui_markdown_set_measure_fn(cb: MeasureFn);
}

/// The one cache measuring and rendering share.
fn shared_documents() -> &'static Arc<DocumentCache> {
    static DOCUMENTS: OnceLock<Arc<DocumentCache>> = OnceLock::new();
    DOCUMENTS.get_or_init(Arc::default)
}

fn clamp_axis(value: f32, min: f32, max: f32) -> f32 {
    let safe_value = if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    };
    let min_bound = if min.is_finite() { min.max(0.0) } else { 0.0 };
    let capped = if max.is_finite() {
        safe_value.min(max.max(0.0))
    } else {
        safe_value
    };
    capped.max(min_bound)
}

fn measure_document(
    document: &Document,
    scroll_bar: f32,
    min_width: f32,
    min_height: f32,
    max_width: f32,
    max_height: f32,
) -> (f32, f32) {
    let width_constraint = if max_width.is_finite() && max_width > 0.0 {
        Some(max_width)
    } else {
        None
    };
    let doc = document.layout(width_constraint, scroll_bar);
    (
        clamp_axis(doc.fitted_width, min_width, max_width),
        clamp_axis(doc.height, min_height, max_height),
    )
}

/// Sizes the encoded snapshot the C++ bridge measures with.
fn measure_json(
    documents: &DocumentCache,
    content_hash: u64,
    json: &CStr,
    scroll_bar: f32,
    min_width: f32,
    min_height: f32,
    max_width: f32,
    max_height: f32,
) -> Option<(f32, f32)> {
    let document = documents.document(content_hash, || serde_json::from_slice(json.to_bytes()))?;
    Some(measure_document(
        &document, scroll_bar, min_width, min_height, max_width, max_height,
    ))
}

#[cfg(not(test))]
extern "C" fn markdown_measure_cb(
    snapshot_json: *const c_char,
    content_hash: u64,
    surface_id: i32,
    min_width: f32,
    min_height: f32,
    max_width: f32,
    max_height: f32,
    out_width: *mut f32,
    out_height: *mut f32,
) {
    let fallback = (
        clamp_axis(0.0, min_width, max_width),
        clamp_axis(0.0, min_height, max_height),
    );
    let result = std::panic::catch_unwind(|| {
        if snapshot_json.is_null() {
            return fallback;
        }
        let json = unsafe { CStr::from_ptr(snapshot_json) };
        measure_json(
            shared_documents(),
            content_hash,
            json,
            scroll_bar_room(surface_id),
            min_width,
            min_height,
            max_width,
            max_height,
        )
        .unwrap_or(fallback)
    })
    .unwrap_or(fallback);

    unsafe {
        if !out_width.is_null() {
            *out_width = result.0;
        }
        if !out_height.is_null() {
            *out_height = result.1;
        }
    }
}

/// What a mounted view shows.
struct MountedView {
    /// Weak, so an unmounted view's props are freed and its entry can be told
    /// apart from a live one.
    props: Weak<Value>,
    document: Arc<Document>,
    layout_key: LayoutKey,
    layout: Arc<LaidOutDocument>,
    parts: Option<ListedParts>,
}

/// The parts core asked for last. It asks on every frame that draws the view, and
/// a message can have thousands.
struct ListedParts {
    wanted: PartsWanted,
    /// How far the tables were scrolled.
    scrolled: Vec<(usize, f32)>,
    listed: Arc<DocumentParts>,
}

struct MarkdownRenderer {
    interaction: Arc<InteractionState>,
    /// What the window's selection covers, by view.
    selected: Mutex<HashMap<i32, SelectedText>>,
    find: FindState,
    documents: Arc<DocumentCache>,
    mounted: Mutex<HashMap<i32, MountedView>>,
}

impl MarkdownRenderer {
    fn new(documents: Arc<DocumentCache>) -> Self {
        Self {
            interaction: Arc::default(),
            selected: Mutex::default(),
            find: FindState::default(),
            documents,
            mounted: Mutex::default(),
        }
    }

    fn picture_in<'a>(
        &self,
        doc: &'a LaidOutDocument,
        tag: i32,
        position: Point<Pixels>,
    ) -> Option<ShownPicture<'a>> {
        let scroll_x = |item| self.interaction.scroll_x(tag, item);
        picture_at(doc, f32::from(position.x), f32::from(position.y), &scroll_x)
    }

    fn layout_for_node(&self, node: &ComponentNode) -> Option<Arc<LaidOutDocument>> {
        // The width it was measured at. A cell that is only just wide enough for its
        // text wraps it in one a fraction of a pixel narrower.
        let width = [node.unrounded.width, node.frame.w];
        let width = width.into_iter().find(|width| *width > 0.0);
        let scroll_bar = scroll_bar_room(node.surface_id);
        let layout_key = layout_key(width, scroll_bar);
        let shown = self
            .mounted()
            .get(&node.tag)
            // The weak pointer keeps its address from being reused, so an equal
            // address is the same props.
            .filter(|view| std::ptr::eq(view.props.as_ptr(), Arc::as_ptr(&node.props)))
            .map(|view| (view.document.clone(), view.layout_key, view.layout.clone()));
        let document = match shown {
            Some((_, shown_at, layout)) if shown_at == layout_key => return Some(layout),
            Some((document, ..)) => document,
            None => {
                let content_hash = node.props.get("contentHash")?.as_u64()?;
                self.documents
                    .document(content_hash, || MarkdownSnapshot::deserialize(&*node.props))?
            }
        };
        let layout = document.layout(width, scroll_bar);
        self.remember(
            node.tag,
            MountedView {
                props: Arc::downgrade(&node.props),
                document,
                layout_key,
                layout: layout.clone(),
                parts: None,
            },
        );
        Some(layout)
    }

    fn parts_for_node(
        &self,
        node: &ComponentNode,
        wanted: PartsWanted,
    ) -> Option<Arc<DocumentParts>> {
        let layout = self.layout_for_node(node)?;
        let scrolled = self.interaction.scrolled(node.tag);
        let mut mounted = self.mounted();
        let view = mounted.get_mut(&node.tag)?;
        let kept = view.parts.as_ref();
        if let Some(kept) = kept.filter(|kept| kept.wanted == wanted && kept.scrolled == scrolled) {
            return Some(kept.listed.clone());
        }
        let scroll_x = |item| {
            let table = scrolled.iter().find(|(table, _)| *table == item);
            table.map_or(0.0, |(_, x)| *x)
        };
        let listed = document_parts(view.document.snapshot(), &layout, &scroll_x, wanted);
        let listed = Arc::new(listed);
        view.parts = Some(ListedParts {
            wanted,
            scrolled,
            listed: listed.clone(),
        });
        Some(listed)
    }

    /// Records what `tag` shows and forgets the views that are gone. Renderers
    /// are not told about unmounts, so their expired props say which those are.
    /// There is no cap: these are the views on screen.
    fn remember(&self, tag: i32, view: MountedView) {
        let mut mounted = self.mounted();
        mounted.retain(|_, view| view.props.strong_count() > 0);
        mounted.insert(tag, view);
        self.find.retain(|tag| mounted.contains_key(&tag));
        self.interaction.retain(|tag| mounted.contains_key(&tag));
        self.selected().retain(|tag, _| mounted.contains_key(tag));
    }

    fn mounted(&self) -> MutexGuard<'_, HashMap<i32, MountedView>> {
        self.mounted.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn selected(&self) -> MutexGuard<'_, HashMap<i32, SelectedText>> {
        self.selected.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl ComponentRenderer for MarkdownRenderer {
    fn render(
        &self,
        _node: &ComponentNode,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        None
    }

    fn content(
        &self,
        node: &ComponentNode,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        let doc = self.layout_for_node(node)?;
        let selected = self.selected().get(&node.tag).copied();
        let highlights = selected.map_or_else(Highlights::default, |part| highlights(&doc, part));
        Some(render::render_document(
            &doc,
            (node.unrounded.x, node.unrounded.y),
            node.tag,
            &self.interaction,
            &highlights,
            self.find.painted(node.tag, &doc).as_ref(),
        ))
    }

    fn parts(&self, node: &ComponentNode, wanted: PartsWanted) -> Arc<[Part]> {
        let parts = self.parts_for_node(node, wanted);
        parts.map_or_else(Arc::default, |parts| parts.parts.clone())
    }

    fn activate_part(
        &self,
        node: &ComponentNode,
        id: u64,
        handle: &StoreHandle,
        _window: &mut Window,
        cx: &mut App,
    ) {
        let Some((stop, doc)) = Stop::from_id(id).zip(self.layout_for_node(node)) else {
            return;
        };
        let report = match stop {
            Stop::Link(link) => link_press(&doc, link).map(PressTarget::report),
            Stop::Task(task) => task_press(&doc, task as usize).map(PressTarget::report),
            Stop::Image(image) => {
                let parts = self.parts_for_node(node, PartsWanted::FocusStops);
                let image = parts.and_then(|parts| parts.images.get(image as usize).cloned());
                image.map(PressTarget::report)
            }
            Stop::Block(block) => block_press(&doc, block as usize),
        };
        if let Some((name, payload)) = report {
            handle.dispatch_event(node.tag, name, &payload, cx);
        }
    }

    /// The view shows a focused link's destination and a focused block's control the
    /// way it does those under the pointer, and tells JavaScript when it paints.
    fn on_part_focus(
        &self,
        node: &ComponentNode,
        id: Option<u64>,
        _handle: &StoreHandle,
        _cx: &mut App,
    ) {
        self.interaction.focus(node.tag, id.and_then(Stop::from_id));
    }

    /// `find(request, query, occurrence, background, color)` counts the occurrences of `query` and
    /// paints one of them, or none for a negative `occurrence`. The answer is `onFindResult`.
    fn command(
        &self,
        node: &ComponentNode,
        name: &str,
        args: &Value,
        handle: &StoreHandle,
        cx: &mut App,
    ) -> bool {
        if name != "find" {
            return false;
        }
        let number = |index| args.get(index).and_then(Value::as_f64).unwrap_or(0.0);
        let color = |index| number(index) as i64 as u32;
        let found = self
            .layout_for_node(node)
            .map(|doc| {
                self.find.find(
                    node.tag,
                    &doc,
                    args.get(1).and_then(Value::as_str).unwrap_or_default(),
                    (number(2) >= 0.0).then_some(number(2) as usize),
                    (color(3), color(4)),
                )
            })
            .unwrap_or_default();
        handle.dispatch_event(
            node.tag,
            "topFindResult",
            &json!({
                "request": number(0),
                "count": found.count,
                "top": found.top,
                "height": found.height,
            }),
            cx,
        );
        true
    }

    fn input(&self, node: &ComponentNode) -> InputSpec {
        InteractionState::input_spec(self.layout_for_node(node).as_deref())
    }

    fn claims_press(&self, _node: &ComponentNode) -> bool {
        true
    }

    fn on_mouse_down(
        &self,
        node: &ComponentNode,
        event: &MouseEvent,
        cx: &mut InputContext<'_>,
    ) -> Propagation {
        let Some(doc) = self.layout_for_node(node) else {
            return Propagation::Continue;
        };
        if doc.selectable && (event.buttons & 1) != 0 {
            cx.select_text(event);
        }
        self.interaction.on_mouse_down(node.tag, &doc, event)
    }

    fn on_mouse_up(
        &self,
        node: &ComponentNode,
        event: &MouseEvent,
        cx: &mut InputContext<'_>,
    ) -> Propagation {
        let Some(doc) = self.layout_for_node(node) else {
            return Propagation::Continue;
        };
        self.interaction.on_mouse_up(node.tag, &doc, event, cx)
    }

    /// A press that selects is no longer one on a link.
    fn on_drag(
        &self,
        node: &ComponentNode,
        phase: DragPhase,
        _event: &MouseEvent,
        _cx: &mut InputContext<'_>,
    ) -> Propagation {
        if phase == DragPhase::Start {
            self.interaction.cancel_press(node.tag);
        }
        Propagation::Continue
    }

    /// Asks JavaScript for the menu of a link. Elsewhere the menu is the text's.
    fn on_context_menu(
        &self,
        node: &ComponentNode,
        trigger: &ContextMenuTrigger,
        cx: &mut InputContext<'_>,
    ) -> Propagation {
        let link = self.layout_for_node(node).and_then(|doc| {
            self.interaction
                .link_menu(node.tag, &doc, trigger.local, trigger.position)
        });
        let Some(link) = link else {
            return Propagation::Continue;
        };
        cx.dispatch_event("topLinkContextMenu", &link);
        Propagation::Stop
    }

    fn picture_at(
        &self,
        node: &ComponentNode,
        position: Point<Pixels>,
        _cx: &mut App,
    ) -> Option<String> {
        let doc = self.layout_for_node(node)?;
        self.picture_in(&doc, node.tag, position)
            .map(|picture| picture.url.to_string())
    }

    fn link_at(
        &self,
        node: &ComponentNode,
        position: Point<Pixels>,
        _cx: &mut App,
    ) -> Option<DraggedLink> {
        let doc = self.layout_for_node(node)?;
        let link = self.interaction.link_at(node.tag, &doc, position)?;
        let document = self.mounted().get(&node.tag)?.document.clone();
        Some(DraggedLink {
            url: link.url.clone(),
            text: link.text.clone().unwrap_or_else(|| link.url.clone()),
            html: copy::link_html(document.snapshot(), link),
        })
    }

    fn tooltip_at(
        &self,
        node: &ComponentNode,
        position: Point<Pixels>,
        _cx: &mut App,
    ) -> Option<String> {
        let doc = self.layout_for_node(node)?;
        self.picture_in(&doc, node.tag, position)?
            .title
            .map(str::to_string)
    }

    fn selectable_text(
        &self,
        node: &ComponentNode,
        _cx: &mut App,
    ) -> Option<Rc<dyn SelectableText>> {
        let layout = self.layout_for_node(node).filter(|doc| doc.selectable)?;
        let document = self.mounted().get(&node.tag)?.document.clone();
        Some(Rc::new(DocumentText {
            document,
            layout,
            scrolled: self.interaction.scrolled(node.tag).into_iter().collect(),
        }))
    }

    fn set_selected_text(
        &self,
        node: &ComponentNode,
        part: Option<SelectedText>,
        _cx: &mut App,
    ) -> bool {
        let mut selected = self.selected();
        let before = match part {
            Some(part) => selected.insert(node.tag, part),
            None => selected.remove(&node.tag),
        };
        before != part
    }
}

pub fn rn_gpui_register() {
    #[cfg(not(test))]
    unsafe {
        rn_gpui_markdown_set_measure_fn(markdown_measure_cb);
    }
    let renderer = Arc::new(MarkdownRenderer::new(shared_documents().clone()));
    register_component_renderer("EnrichedMarkdown", renderer.clone());
    register_component_renderer("EnrichedMarkdownText", renderer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document_cache::{LAYOUT_PASSES, SNAPSHOT_PARSES};
    use crate::model::{AstNode, BlockStyle, MarkdownStyle};
    use std::collections::HashMap;

    fn sample_paragraph_snapshot(text: &str) -> MarkdownSnapshot {
        let mut text_node = AstNode {
            node_type: "Text".to_string(),
            content: Some(text.to_string()),
            ..Default::default()
        };
        if text.is_empty() {
            text_node.content = None;
        }
        let para = AstNode {
            node_type: "Paragraph".to_string(),
            children: if text.is_empty() {
                None
            } else {
                Some(vec![text_node])
            },
            ..Default::default()
        };
        MarkdownSnapshot {
            content_hash: if text.is_empty() { 1 } else { 2 },
            ast: AstNode {
                node_type: "Document".to_string(),
                children: Some(vec![para]),
                attributes: Some(HashMap::new()),
                ..Default::default()
            },
            style: MarkdownStyle {
                paragraph: BlockStyle {
                    font_size: 15.0,
                    line_height: 21.0,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// A snapshot as the bridge encodes it. `serde_json` does not write every
    /// float back the way `folly::toJson` wrote it (this font size returns one
    /// digit off), so nothing may identify a snapshot by re-serializing props.
    fn bridge_json(content_hash: u64) -> String {
        bridge_json_with_paragraphs(content_hash, 1)
    }

    /// A message `paragraphs` paragraphs tall, so its height says which message it is.
    fn bridge_json_with_paragraphs(content_hash: u64, paragraphs: usize) -> String {
        bridge_json_styled(content_hash, paragraphs, 15.399999618530273)
    }

    fn bridge_json_styled(content_hash: u64, paragraphs: usize, font_size: f64) -> String {
        let paragraph = format!(
            r#"{{"type":"Paragraph","children":[{{"type":"Text","content":"{}"}}]}}"#,
            "word ".repeat(40)
        );
        let children = vec![paragraph; paragraphs].join(",");
        format!(
            r#"{{"style":{{"paragraph":{{"lineHeight":21.0,"fontSize":{font_size}}}}},"selectable":true,"contentHash":{content_hash},"ast":{{"type":"Document","children":[{children}]}}}}"#
        )
    }

    fn renderer() -> MarkdownRenderer {
        MarkdownRenderer::new(Arc::default())
    }

    fn mounted(tag: i32, json: &str, width: f32) -> ComponentNode {
        let mut node = ComponentNode {
            component: "EnrichedMarkdownText".to_string(),
            tag,
            surface_id: 1,
            frame: Default::default(),
            unrounded: Default::default(),
            scale: (1.0, 1.0),
            props: Arc::new(serde_json::from_str(json).expect("props")),
            parent: None,
            children: Vec::new(),
        };
        node.frame.w = width;
        node
    }

    fn measure(
        renderer: &MarkdownRenderer,
        content_hash: u64,
        json: &str,
        width: f32,
    ) -> (f32, f32) {
        let json = std::ffi::CString::new(json).expect("no nul bytes");
        let documents = &renderer.documents;
        measure_json(
            documents,
            content_hash,
            &json,
            0.0,
            0.0,
            0.0,
            width,
            f32::INFINITY,
        )
        .expect("measured")
    }

    #[test]
    fn rendering_reuses_the_layout_and_snapshot_measuring_built() {
        let json = bridge_json(101);
        let renderer = renderer();
        SNAPSHOT_PARSES.set(0);
        LAYOUT_PASSES.set(0);

        let (_, height) = measure(&renderer, 101, &json, 400.0);
        let mut node = mounted(1, &json, 400.0);
        let doc = renderer.layout_for_node(&node).expect("layout");

        assert_eq!((SNAPSHOT_PARSES.get(), LAYOUT_PASSES.get()), (1, 1));
        assert_eq!(doc.height, height);

        // A sidebar drag: same props, new width.
        let (_, narrow_height) = measure(&renderer, 101, &json, 300.0);
        node.frame.w = 300.0;
        let narrow = renderer.layout_for_node(&node).expect("layout");

        assert_eq!((SNAPSHOT_PARSES.get(), LAYOUT_PASSES.get()), (1, 2));
        assert_eq!(narrow.height, narrow_height);
    }

    #[test]
    fn a_drag_back_and_forth_keeps_every_mounted_message_laid_out() {
        let renderer = renderer();
        // More messages than are kept once unmounted. Each is one paragraph taller than the last,
        // so a layout returned for the wrong message has the wrong height.
        let messages: Vec<(u64, String)> = (0..100)
            .map(|i| {
                (
                    1000 + i,
                    bridge_json_with_paragraphs(1000 + i, i as usize + 1),
                )
            })
            .collect();
        let mut nodes: Vec<ComponentNode> = messages
            .iter()
            .enumerate()
            .map(|(index, (_, json))| mounted(index as i32, json, 500.0))
            .collect();
        let widths = [500.0, 499.0];
        let mut heights = Vec::new();
        for width in widths {
            let row: Vec<f32> = messages
                .iter()
                .zip(&mut nodes)
                .map(|((key, json), node)| {
                    let (_, height) = measure(&renderer, *key, json, width);
                    node.frame.w = width;
                    renderer.layout_for_node(node).expect("layout");
                    height
                })
                .collect();
            assert!(
                row.windows(2).all(|pair| pair[0] < pair[1]),
                "every message is a different height at {width}: {row:?}"
            );
            heights.push(row);
        }
        SNAPSHOT_PARSES.set(0);
        LAYOUT_PASSES.set(0);

        // Dragging back and forth parses and lays out nothing, and every message gets its own
        // layout.
        for (seen, width) in [(0, 500.0), (1, 499.0), (0, 500.0)] {
            for (index, ((key, json), node)) in messages.iter().zip(&mut nodes).enumerate() {
                let (_, height) = measure(&renderer, *key, json, width);
                node.frame.w = width;
                let doc = renderer.layout_for_node(node).expect("layout");
                assert_eq!(height, heights[seen][index], "measure of message {index}");
                assert_eq!(
                    doc.height, heights[seen][index],
                    "layout of message {index}"
                );
            }
        }
        assert_eq!((SNAPSHOT_PARSES.get(), LAYOUT_PASSES.get()), (0, 0));
    }

    #[test]
    fn the_parts_of_a_message_are_listed_once() {
        let word = "w".repeat(40);
        let cells = format!(
            r#"{{"type":"TableCell","children":[{{"type":"Text","content":"{word}"}}]}},{{"type":"TableCell","children":[{{"type":"Link","attributes":{{"url":"https://example.com"}},"children":[{{"type":"Text","content":"link"}}]}}]}}"#
        );
        let json = format!(
            r#"{{"style":{{"table":{{"fontSize":20.0,"lineHeight":20.0}}}},"contentHash":2500,"ast":{{"type":"Document","children":[{{"type":"Table","children":[{{"type":"TableHead","children":[{{"type":"TableRow","children":[{cells}]}}]}}]}}]}}}}"#
        );
        let renderer = renderer();
        let mut node = mounted(77, &json, 300.0);
        let stops = |node: &ComponentNode| renderer.parts(node, PartsWanted::FocusStops);
        let first = stops(&node);
        assert_eq!(first.len(), 1);
        assert!(Arc::ptr_eq(&first, &stops(&node)));

        // The link goes where its table is scrolled.
        let (handle, _) = renderer.interaction.acquire_scroll(77, 0);
        handle.set_offset(gpui::point(gpui::px(-30.0), gpui::px(0.0)));
        let scrolled = stops(&node);
        assert_eq!(scrolled[0].bounds.x, first[0].bounds.x - 30.0);
        assert!(Arc::ptr_eq(&scrolled, &stops(&node)));

        node.frame.w = 280.0;
        assert!(!Arc::ptr_eq(&scrolled, &stops(&node)));
        let all = renderer.parts(&node, PartsWanted::All);
        assert_eq!(all[0].role, gpui::Role::Table);
    }

    /// A message of one paragraph `bytes` long.
    fn bridge_json_of_size(content_hash: u64, bytes: usize) -> String {
        let text = "word ".repeat(bytes / 5);
        format!(
            r#"{{"style":{{}},"selectable":true,"contentHash":{content_hash},"ast":{{"type":"Document","children":[{{"type":"Paragraph","children":[{{"type":"Text","content":"{text}"}}]}}]}}}}"#
        )
    }

    /// Shows and unmounts `count` other messages, as scrolling through a chat does.
    fn scroll_past(renderer: &MarkdownRenderer, first_hash: u64, count: u64) {
        for hash in first_hash..first_hash + count {
            let json = bridge_json(hash);
            measure(renderer, hash, &json, 400.0);
            renderer
                .layout_for_node(&mounted(hash as i32, &json, 400.0))
                .expect("layout");
        }
    }

    #[test]
    fn a_mounted_message_is_never_parsed_again() {
        let renderer = renderer();
        let json = bridge_json(2000);
        let node = mounted(1, &json, 400.0);
        measure(&renderer, 2000, &json, 400.0);
        renderer.layout_for_node(&node).expect("layout");
        scroll_past(&renderer, 3000, 300);
        SNAPSHOT_PARSES.set(0);

        // A resize step measures before it renders.
        measure(&renderer, 2000, &json, 390.0);

        assert_eq!(SNAPSHOT_PARSES.get(), 0);
    }

    #[test]
    fn an_unmounted_message_is_released_once_newer_ones_replace_it() {
        let renderer = renderer();
        let node = mounted(1, &bridge_json(4000), 400.0);
        let released = Arc::downgrade(&renderer.layout_for_node(&node).expect("layout"));
        drop(node);

        scroll_past(&renderer, 4001, 100);

        assert!(released.upgrade().is_none());
    }

    #[test]
    fn large_unmounted_messages_are_released_by_size() {
        let renderer = renderer();
        let node = mounted(1, &bridge_json_of_size(5000, 1 << 20), 400.0);
        let released = Arc::downgrade(&renderer.layout_for_node(&node).expect("layout"));
        drop(node);

        // Far fewer messages than are kept, but more than the bytes kept.
        for hash in 5001..5007 {
            let node = mounted(hash as i32, &bridge_json_of_size(hash, 1 << 20), 400.0);
            renderer.layout_for_node(&node).expect("layout");
        }

        assert!(released.upgrade().is_none());
    }

    #[test]
    fn unshown_messages_are_reused_and_the_least_recently_used_goes_first() {
        let renderer = renderer();
        let measure_hash = |hash| measure(&renderer, hash, &bridge_json(hash), 400.0);
        // As many messages as are kept, none of them shown.
        for hash in 8000..8064 {
            measure_hash(hash);
        }
        SNAPSHOT_PARSES.set(0);
        measure_hash(8000);
        assert_eq!(SNAPSHOT_PARSES.get(), 0, "the oldest is still kept");

        // One more than are kept pushes out the one used longest ago.
        measure_hash(8064);
        SNAPSHOT_PARSES.set(0);
        measure_hash(8000);
        assert_eq!(SNAPSHOT_PARSES.get(), 0, "used again, so kept");
        measure_hash(8001);
        assert_eq!(SNAPSHOT_PARSES.get(), 1, "untouched, so gone");
    }

    #[test]
    fn large_unshown_messages_are_reused_within_the_byte_budget() {
        let renderer = renderer();
        let measure_hash =
            |hash| measure(&renderer, hash, &bridge_json_of_size(hash, 1 << 20), 400.0);
        // Three of these fit the budget and four do not.
        for hash in 9000..9003 {
            measure_hash(hash);
        }
        SNAPSHOT_PARSES.set(0);
        for hash in [9000, 9001, 9002] {
            measure_hash(hash);
        }
        assert_eq!(SNAPSHOT_PARSES.get(), 0, "all three are kept");

        measure_hash(9003);
        SNAPSHOT_PARSES.set(0);
        measure_hash(9001);
        measure_hash(9002);
        assert_eq!(SNAPSHOT_PARSES.get(), 0, "the newer ones are kept");
        measure_hash(9000);
        assert_eq!(SNAPSHOT_PARSES.get(), 1, "the oldest made room");
    }

    #[test]
    fn keeps_the_last_two_widths_of_a_message() {
        let renderer = renderer();
        let json = bridge_json(6000);
        for width in [500.0, 499.0, 498.0] {
            measure(&renderer, 6000, &json, width);
        }
        LAYOUT_PASSES.set(0);

        measure(&renderer, 6000, &json, 499.0);
        measure(&renderer, 6000, &json, 498.0);
        assert_eq!(LAYOUT_PASSES.get(), 0);

        measure(&renderer, 6000, &json, 500.0);
        assert_eq!(LAYOUT_PASSES.get(), 1);
    }

    #[test]
    fn a_restyled_message_never_shows_the_old_style() {
        let renderer = renderer();
        let plain = bridge_json(7000);
        let large = bridge_json_styled(7001, 1, 30.0);
        let plain_heights = [
            measure(&renderer, 7000, &plain, 400.0).1,
            measure(&renderer, 7000, &plain, 300.0).1,
        ];
        let large_heights = [
            measure(&renderer, 7001, &large, 400.0).1,
            measure(&renderer, 7001, &large, 300.0).1,
        ];
        assert_ne!(plain_heights, large_heights);

        // The same view takes the new style, then the old one again, mid-resize.
        for (json, heights) in [
            (&plain, plain_heights),
            (&large, large_heights),
            (&plain, plain_heights),
        ] {
            for (width, height) in [(400.0, heights[0]), (300.0, heights[1])] {
                let doc = renderer
                    .layout_for_node(&mounted(1, json, width))
                    .expect("layout");
                assert_eq!(doc.height, height);
            }
        }
    }

    #[test]
    fn measuring_clamps_to_minimum_and_maximum_constraints() {
        let short = sample_paragraph_snapshot("Short reply");
        let (w, h) = measure_document(&Document::new(short), 0.0, 804.0, 0.0, 804.0, f32::INFINITY);
        assert!((w - 804.0).abs() < 0.01, "expected 804.0 width, got {w}");
        assert!(h > 0.0);

        let short = Document::new(sample_paragraph_snapshot("Short reply"));
        let (fw, fh) = measure_document(&short, 0.0, 0.0, 0.0, 804.0, f32::INFINITY);
        assert!(
            fw > 40.0 && fw < 120.0,
            "expected the width of the text, got {fw}"
        );
        assert_eq!(short.layout(Some(fw), 0.0).height, fh);

        let empty = sample_paragraph_snapshot("");
        let (ew, eh) = measure_document(
            &Document::new(empty),
            0.0,
            804.0,
            22.0,
            804.0,
            f32::INFINITY,
        );
        assert!((ew - 804.0).abs() < 0.01);
        assert!((eh - 22.0).abs() < 0.01);

        let tall = sample_paragraph_snapshot("Word ".repeat(80).trim());
        let (cw, ch) = measure_document(&Document::new(tall), 0.0, 0.0, 0.0, 120.0, 40.0);
        assert_eq!(cw, 120.0);
        assert!(ch <= 40.0);
    }
}
