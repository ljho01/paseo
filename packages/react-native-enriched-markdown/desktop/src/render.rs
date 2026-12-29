//! Paints a laid out document.
//!
//! Boxes and text are painted by one canvas, and by one more for each table,
//! because a table scrolls and has round corners. Only pictures are elements of
//! their own: they load, and may move.

use crate::find::FoundText;
use crate::image_source::ImageSource;
use crate::inline::{device_scale, AtomKind, Background, InlineLayout, Rect};
use crate::interaction::{release_scroll, InteractionState, Report};
use crate::layout::{
    checkbox_box, CellPart, LaidOutBox, LaidOutDocument, LaidOutFormula, LaidOutItem,
    LaidOutPicture, LaidOutTable, MarkerShape,
};
use crate::model::hs_color;
use crate::selection::{BlockSource, Highlights};
use gpui::{
    canvas, div, point, px, size, AnyElement, App, Bounds, Corners, CursorStyle, Edges, Element,
    ElementId, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, MouseExitEvent, MouseMoveEvent, ParentElement,
    PathBuilder, PathStyle, Pixels, Point, StatefulInteractiveElement, StrokeOptions, Style,
    Styled, StyledImage, Window,
};
use react_native_gpui::extensions::store_handle;
use react_native_gpui::host_component::{border_width, past_child_edge, ScrollBar};
use std::sync::Arc;

/// The highlight of a selection the app did not give a color for.
const DEFAULT_SELECTION_COLOR: u32 = 0x663B_82F6;
/// The fill and the corners of a browser's checkbox.
const CHECKBOX_FILL: u32 = 0xFFFF_FFFF;
const CHECKBOX_RADIUS: f32 = 2.0;
/// How far a chip may reach out of the row its text is on.
const CHIP_OVERHANG: f32 = 8.0;
/// The button drawn on a video, which opens it.
const PLAY_SIZE: f32 = 56.0;
const PLAY_ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 56 56"><circle cx="28" cy="28" r="28" fill="#fff" fill-opacity=".2"/><path fill="#fff" d="M22 17.5v21a1 1 0 0 0 1.5.9l17.5-10.5a1 1 0 0 0 0-1.8L23.5 16.6A1 1 0 0 0 22 17.5z"/></svg>"##;

/// What one canvas paints, relative to its top left corner.
#[derive(Default)]
struct Sheet {
    boxes: Vec<LaidOutBox>,
    markers: Vec<(Rect, MarkerShape, u32)>,
    texts: Vec<SheetText>,
    /// Each with its highlights, from its corner.
    formulas: Vec<(Arc<LaidOutFormula>, Vec<Rect>)>,
    /// Places the pointer changes over that are not text.
    hotspots: Vec<(Rect, CursorStyle)>,
}

struct SheetText {
    x: f32,
    y: f32,
    text: Arc<InlineLayout>,
    /// The occurrence a find bar is on, and its color.
    found: Vec<Rect>,
    found_color: u32,
    selected: Vec<Rect>,
}

/// What every canvas of a document needs.
#[derive(Clone)]
struct Painter {
    doc: Arc<LaidOutDocument>,
    tag: i32,
    interaction: Arc<InteractionState>,
    /// Where the document begins in its view.
    start: Start,
}

/// How far past a device pixel something begins. Layout puts a view and what is in
/// it on whole pixels, and a browser sets the text in it by the place from before.
type Start = (f32, f32);

/// Where what [`place`] puts at `rect` begins.
fn start_of(rect: Rect) -> Start {
    (past_child_edge(rect.x), past_child_edge(rect.y))
}

fn start_point((x, y): Start) -> Point<Pixels> {
    point(px(x), px(y))
}

/// `start` is how far right of and below the view's corner the document begins.
pub fn render_document(
    doc: &Arc<LaidOutDocument>,
    start: (f32, f32),
    tag: i32,
    interaction: &Arc<InteractionState>,
    highlights: &Highlights,
    found: Option<&FoundText>,
) -> AnyElement {
    let painter = Painter {
        doc: doc.clone(),
        tag,
        interaction: interaction.clone(),
        start,
    };
    let (x, y) = start;
    let mut sheet = Sheet::default();
    let mut children = Vec::new();
    let mut pictures = Pictures {
        tag,
        count: 0,
        selection: painter.selection_color(),
    };
    for (index, item) in doc.items.iter().enumerate() {
        let source = BlockSource::Item(index);
        let selected = || highlights.rects(source).to_vec();
        match item {
            LaidOutItem::Text(text) => {
                let mut selected = selected();
                let at = (x + text.x, y + text.y);
                pictures.push_inline(&text.text, at, &mut selected, &mut children);
                sheet.push_text(
                    text.x,
                    text.y,
                    &text.text,
                    selected,
                    found_in(found, source),
                );
            }
            LaidOutItem::Box(laid_out) => sheet.boxes.push(*laid_out),
            LaidOutItem::Marker { rect, shape, color } => {
                sheet.markers.push((*rect, *shape, *color));
            }
            LaidOutItem::Code(code) => {
                sheet.boxes.push(code.frame);
                if !code.scrolls() {
                    sheet.push_text(
                        code.x,
                        code.y,
                        &code.text,
                        selected(),
                        found_in(found, source),
                    );
                    continue;
                }
                let mut inner = Sheet::default();
                inner.push_text(0.0, 0.0, &code.text, selected(), found_in(found, source));
                let content = (code.text.content_width, code.text.height);
                let frame = Rect {
                    x: x + code.x,
                    y: y + code.y,
                    width: code.width,
                    height: code.text.height,
                };
                children.push(
                    place(div(), frame)
                        .child(painter.scroller(
                            index,
                            (frame.width, frame.height),
                            content,
                            painter.canvas(inner, start_of(frame), content),
                        ))
                        .into_any_element(),
                );
            }
            LaidOutItem::Table(table) => {
                children.push(painter.table(index, table, highlights, found, &mut pictures));
            }
            LaidOutItem::Formula(formula) => {
                sheet.boxes.push(LaidOutBox {
                    rect: formula.rect,
                    background: formula.background,
                    ..Default::default()
                });
                if formula.scrolls() {
                    children.push(painter.formula(index, formula, selected()));
                } else {
                    sheet.formulas.push((formula.clone(), selected()));
                }
            }
            LaidOutItem::Picture(picture) => {
                sheet.push_hotspot(picture);
                children.push(pictures.element(picture, start));
                pictures.push_tint(highlights.rects(source), start, &mut children);
            }
            // JavaScript draws it.
            LaidOutItem::Embed(_) => {}
            LaidOutItem::Video(video) => {
                sheet.boxes.push(LaidOutBox {
                    rect: video.rect,
                    background: video.background,
                    radius: video.radius,
                    ..Default::default()
                });
                sheet.hotspots.push((video.rect, CursorStyle::PointingHand));
                let center = |from: f32, length: f32| from + (length - PLAY_SIZE) / 2.0;
                let rect = Rect {
                    x: x + center(video.rect.x, video.rect.width),
                    y: y + center(video.rect.y, video.rect.height),
                    width: PLAY_SIZE,
                    height: PLAY_SIZE,
                };
                let icon = ImageSource::svg(PLAY_ICON);
                children.push(
                    place(div(), rect)
                        .child(
                            icon.picture(Default::default(), PLAY_SIZE, PLAY_SIZE)
                                .size_full(),
                        )
                        .into_any_element(),
                );
                pictures.push_tint(highlights.rects(source), start, &mut children);
            }
        }
    }
    let content = (doc.width.max(0.0), doc.height.max(0.0));
    div()
        .relative()
        .w(px(content.0))
        .h(px(content.1))
        .child(painter.document_canvas(sheet, content))
        .children(children)
        .into_any_element()
}

/// `found` when it is in the text at `source`.
fn found_in(found: Option<&FoundText>, source: BlockSource) -> Option<&FoundText> {
    found.filter(|found| found.source == source)
}

impl Sheet {
    fn push_text(
        &mut self,
        x: f32,
        y: f32,
        text: &Arc<InlineLayout>,
        selected: Vec<Rect>,
        found: Option<&FoundText>,
    ) {
        for (atom, rect) in text.atoms() {
            if let AtomKind::Image {
                pressable: true, ..
            } = atom.kind
            {
                self.hotspots.push((rect.moved(x, y), CursorStyle::ZoomIn));
            }
        }
        self.texts.push(SheetText {
            x,
            y,
            text: found.map_or(text, |found| &found.text).clone(),
            found: found.map_or_else(Vec::new, |found| found.rects.clone()),
            found_color: found.map_or(0, |found| found.background),
            selected,
        });
    }

    fn push_hotspot(&mut self, picture: &LaidOutPicture) {
        let cursor = if picture.link.is_some() {
            CursorStyle::PointingHand
        } else if picture.pressable {
            CursorStyle::ZoomIn
        } else {
            return;
        };
        self.hotspots.push((picture.rect, cursor));
    }

    /// Claims the places the pointer changes over, those in `visible`.
    fn insert_hotspots(
        &self,
        origin: Point<Pixels>,
        window: &mut Window,
    ) -> Vec<(Hitbox, CursorStyle)> {
        let visible = window.content_mask().bounds;
        let mut placed = Vec::new();
        let mut insert = |rect: Rect, cursor| {
            let bounds = bounds_of(rect, origin);
            if bounds.intersects(&visible) {
                placed.push((window.insert_hitbox(bounds, HitboxBehavior::Normal), cursor));
            }
        };
        for text in &self.texts {
            let mut links: Vec<u32> = Vec::new();
            for run in &text.text.text.runs {
                if let Some(link) = run.style.link.filter(|link| links.last() != Some(link)) {
                    links.push(link);
                }
            }
            for link in links {
                for rect in text.text.link_rects(link) {
                    insert(rect.moved(text.x, text.y), CursorStyle::PointingHand);
                }
            }
        }
        for (rect, cursor) in &self.hotspots {
            insert(*rect, *cursor);
        }
        placed
    }
}

impl Painter {
    /// The canvas under a whole document, which also follows the pointer.
    fn document_canvas(&self, sheet: Sheet, (width, height): (f32, f32)) -> impl IntoElement {
        let painter = self.clone();
        let start = start_point(self.start);
        canvas(
            move |bounds, window, _| {
                let whole = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                let hotspots = sheet.insert_hotspots(bounds.origin + start, window);
                (sheet, whole, hotspots)
            },
            move |bounds, (sheet, whole, hotspots), window, cx| {
                painter.follow_pointer(bounds.origin + start, whole, window, cx);
                painter.paint(&sheet, bounds, bounds.origin + start, &hotspots, window);
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .w(px(width))
        .h(px(height))
    }

    fn canvas(&self, sheet: Sheet, start: Start, (width, height): (f32, f32)) -> impl IntoElement {
        let painter = self.clone();
        let start = start_point(start);
        canvas(
            move |bounds, window, _| {
                let hotspots = sheet.insert_hotspots(bounds.origin + start, window);
                (sheet, hotspots)
            },
            move |bounds, (sheet, hotspots), window, _| {
                painter.paint(&sheet, bounds, bounds.origin + start, &hotspots, window);
            },
        )
        .w(px(width))
        .h(px(height))
    }

    /// Keeps the hovered link and blocks current: when the pointer moves, and when
    /// the document moves under it.
    fn follow_pointer(
        &self,
        origin: Point<Pixels>,
        whole: Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let tag = self.tag;
        let hover = {
            let (doc, interaction) = (self.doc.clone(), self.interaction.clone());
            let on_document = from_window(window);
            move |pointer: Option<Point<Pixels>>| {
                let pointer = pointer.map(|at| {
                    let at = on_document(at) - origin;
                    (f32::from(at.x), f32::from(at.y))
                });
                let before = interaction.hovered_link(tag, &doc);
                let reports = interaction.hover(tag, &doc, pointer);
                (reports, before != interaction.hovered_link(tag, &doc))
            }
        };
        let pointer = whole.is_hovered(window).then(|| window.mouse_position());
        send(tag, hover(pointer).0, cx);

        let view = window.current_view();
        window.on_mouse_event({
            let hover = hover.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                // The view the pointer went to may keep the move to itself.
                if !phase.capture() {
                    return;
                }
                let pointer = whole.is_hovered(window).then_some(event.position);
                let (reports, repaints) = hover(pointer);
                send(tag, reports, cx);
                if repaints {
                    cx.notify(view);
                }
            }
        });
        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
            if phase.capture() {
                let (reports, repaints) = hover(None);
                send(tag, reports, cx);
                if repaints {
                    cx.notify(view);
                }
            }
        });
    }

    fn paint(
        &self,
        sheet: &Sheet,
        bounds: Bounds<Pixels>,
        origin: Point<Pixels>,
        hotspots: &[(Hitbox, CursorStyle)],
        window: &mut Window,
    ) {
        for (hitbox, cursor) in hotspots {
            window.set_cursor_style(*cursor, hitbox);
        }
        let mask = window.content_mask().bounds;
        let top = f32::from(mask.top() - origin.y) - CHIP_OVERHANG;
        let bottom = f32::from(mask.bottom() - origin.y) + CHIP_OVERHANG;
        let is_visible = |rect: &Rect| rect.y < bottom && rect.bottom() > top;
        let visible = |text: &&SheetText| text.y < bottom && text.y + text.text.height > top;
        let layer = bounds.dilate(px(CHIP_OVERHANG));
        if layer.intersect(&mask).is_empty() {
            return;
        }
        let selection = self.selection_color();
        let hovered = self.interaction.hovered_link(self.tag, &self.doc);
        let mut strikes = Vec::new();
        // In a layer all boxes are under all lines, and those under all glyphs.
        window.paint_layer(layer, |window| {
            for laid_out in sheet
                .boxes
                .iter()
                .filter(|laid_out| is_visible(&laid_out.rect))
            {
                paint_box(laid_out, origin, window);
            }
            for (rect, shape, color) in &sheet.markers {
                if is_visible(rect) {
                    paint_marker(*rect, *shape, hs_color(*color), origin, window);
                }
            }
            for (formula, selected) in &sheet.formulas {
                if is_visible(&formula.rect) {
                    let mask = gpui::ContentMask {
                        bounds: snapped(formula.rect, origin),
                    };
                    window.with_content_mask(Some(mask), |window| {
                        let origin = bounds_of(formula.rect, origin).origin;
                        paint_formula(formula, selected, selection, origin, window);
                    });
                }
            }
            for text in sheet.texts.iter().filter(visible) {
                let origin = origin + point(px(text.x), px(text.y));
                let (top, bottom) = (top - text.y, bottom - text.y);
                for background in text.text.backgrounds(top, bottom) {
                    paint_background(&background, origin, window);
                }
                for rect in &text.found {
                    window.paint_quad(gpui::fill(
                        snapped(*rect, origin),
                        hs_color(text.found_color),
                    ));
                }
                for rect in &text.selected {
                    window.paint_quad(gpui::fill(bounds_of(*rect, origin), selection));
                }
                for line in text.text.underlines(top, bottom, hovered) {
                    paint_rule(
                        Rect {
                            x: line.x,
                            y: line.y,
                            width: line.width,
                            height: line.thickness,
                        },
                        line.color,
                        origin,
                        window,
                    );
                }
                self.paint_atoms(&text.text, origin, (top, bottom), window);
                paint_glyphs(&text.text, origin, (top, bottom), window);
                let mut strike = |rect: Rect, color| {
                    strikes.push((rect.moved(text.x, text.y), color));
                };
                for line in text.text.strikethroughs(top, bottom, false) {
                    strike(line.rect(), line.color);
                }
                if text.selected.is_empty() {
                    continue;
                }
                for line in text.text.strikethroughs(top, bottom, true) {
                    let rect = line.rect();
                    for part in text.selected.iter().filter_map(|part| part.part_of(&rect)) {
                        strike(part, line.color);
                    }
                }
            }
        });
        if !strikes.is_empty() {
            window.paint_layer(layer, |window| {
                for (rect, color) in strikes {
                    paint_rule(rect, color, origin, window);
                }
            });
        }
    }

    fn paint_atoms(
        &self,
        text: &InlineLayout,
        origin: Point<Pixels>,
        (top, bottom): (f32, f32),
        window: &mut Window,
    ) {
        for (atom, rect) in text.atoms() {
            if rect.y > bottom || rect.bottom() < top {
                continue;
            }
            match &atom.kind {
                AtomKind::Formula {
                    formula,
                    base,
                    color,
                    ..
                } => {
                    let origin = origin + point(px(rect.x), px(rect.y + atom.baseline));
                    formula.paint(base, origin, hs_color(*color), window);
                }
                AtomKind::Checkbox(task) => {
                    let is_checked = self.doc.tasks.get(*task).is_some_and(|task| task.checked);
                    self.paint_checkbox(checkbox_box(rect), is_checked, origin, window);
                }
                AtomKind::Image { .. } => {}
            }
        }
    }

    fn selection_color(&self) -> Hsla {
        hs_color(if self.doc.selection_color >> 24 == 0 {
            DEFAULT_SELECTION_COLOR
        } else {
            self.doc.selection_color
        })
    }

    fn paint_checkbox(
        &self,
        rect: Rect,
        is_checked: bool,
        origin: Point<Pixels>,
        window: &mut Window,
    ) {
        let colors = self.doc.task_colors;
        let bounds = snapped(rect, origin);
        paint_box(
            &LaidOutBox {
                rect,
                background: if is_checked {
                    colors.checked
                } else {
                    CHECKBOX_FILL
                },
                border_color: if is_checked { 0 } else { colors.border },
                border_width: border_width(1.0),
                radius: CHECKBOX_RADIUS,
            },
            origin,
            window,
        );
        if !is_checked {
            return;
        }
        // The mark Chromium draws.
        let at =
            |x: f32, y: f32| bounds.origin + point(bounds.size.width * x, bounds.size.height * y);
        let mut mark = PathBuilder::stroke(bounds.size.height * 0.16);
        mark.move_to(at(0.2, 0.5));
        mark.line_to(at(0.4, 0.7));
        mark.line_to(at(0.8, 0.2));
        if let Ok(mark) = mark.build() {
            window.paint_path(mark, hs_color(colors.mark));
        }
    }

    fn table(
        &self,
        index: usize,
        table: &LaidOutTable,
        highlights: &Highlights,
        found: Option<&FoundText>,
        pictures: &mut Pictures,
    ) -> AnyElement {
        let rect = table.rect.moved(self.start.0, self.start.1);
        let start = start_of(rect);
        let mut sheet = Sheet::default();
        let mut children = Vec::new();
        for (cell_index, cell) in table.cells.iter().enumerate() {
            sheet.boxes.push(LaidOutBox {
                rect: cell.rect,
                background: cell.background,
                ..Default::default()
            });
            for (part_index, part) in cell.parts.iter().enumerate() {
                match part {
                    CellPart::Text { x, y, text } => {
                        let source = BlockSource::TableCell {
                            item: index,
                            cell: cell_index,
                            part: part_index,
                        };
                        let mut selected = highlights.rects(source).to_vec();
                        let at = (start.0 + x, start.1 + y);
                        pictures.push_inline(text, at, &mut selected, &mut children);
                        sheet.push_text(*x, *y, text, selected, found_in(found, source));
                    }
                    CellPart::Picture(picture) => {
                        let source = BlockSource::TableCell {
                            item: index,
                            cell: cell_index,
                            part: part_index,
                        };
                        sheet.push_hotspot(picture);
                        children.push(pictures.element(picture, start));
                        pictures.push_tint(highlights.rects(source), start, &mut children);
                    }
                    CellPart::Formula(formula) => {
                        sheet.boxes.push(LaidOutBox {
                            rect: formula.rect,
                            background: formula.background,
                            ..Default::default()
                        });
                        let source = BlockSource::TableCell {
                            item: index,
                            cell: cell_index,
                            part: part_index,
                        };
                        let selected = highlights.rects(source).to_vec();
                        sheet.formulas.push((formula.clone(), selected));
                    }
                }
            }
        }
        for rule in &table.rules {
            sheet.boxes.push(LaidOutBox {
                rect: *rule,
                background: table.border_color,
                ..Default::default()
            });
        }
        let content = (table.content_width, table.content_height);
        let body = div()
            .relative()
            .w(px(content.0))
            .h(px(content.1))
            .child(self.canvas(sheet, start, content))
            .children(children);
        let frame = place(div(), rect)
            .overflow_hidden()
            .rounded(px(table.radius))
            .overflow_clips_corners();
        if table.scrolls() {
            frame.child(self.scrolling(index, rect, content, body))
        } else {
            frame.child(body)
        }
        .into_any_element()
    }

    /// A formula that is wider than its place.
    fn formula(
        &self,
        index: usize,
        laid_out: &Arc<LaidOutFormula>,
        selected: Vec<Rect>,
    ) -> AnyElement {
        let content = (laid_out.content_width, laid_out.content_height);
        let rect = laid_out.rect.moved(self.start.0, self.start.1);
        let start = start_point(start_of(rect));
        let formula = laid_out.clone();
        let selection = self.selection_color();
        let body = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                window.paint_layer(bounds, |window| {
                    let origin = bounds.origin + start;
                    paint_formula(&formula, &selected, selection, origin, window);
                });
            },
        )
        .w(px(content.0))
        .h(px(content.1));
        place(div(), rect)
            .overflow_hidden()
            .child(self.scrolling(index, rect, content, body))
            .into_any_element()
    }

    /// `body` in a sideways scroller with its scroll bar, which is under it or, for
    /// a user whose bars hide, over its end.
    fn scrolling(
        &self,
        index: usize,
        rect: Rect,
        content: (f32, f32),
        body: impl IntoElement,
    ) -> impl IntoElement {
        let (handle, _) = self.interaction.acquire_scroll(self.tag, index);
        let bar = ("md-scroll-bar", ((self.tag as u64) << 24) | index as u64);
        let bar = ScrollBar::horizontal(bar, self.tag, &handle, rect.width, content.0)
            .color(self.doc.scrollbar_color);
        // The bar is on the bottom edge once both edges are at whole pixels.
        div()
            .relative()
            .w_full()
            .h(snapped(rect, Point::default()).size.height)
            .child(self.scroller(index, (rect.width, content.1), content, body))
            .child(bar)
    }

    /// `body` in a sideways scroller whose offset hit testing reads. The guard
    /// drops that offset when the scroller leaves the tree.
    fn scroller(
        &self,
        index: usize,
        (width, height): (f32, f32),
        content: (f32, f32),
        body: impl IntoElement,
    ) -> impl IntoElement {
        let (handle, generation) = self.interaction.acquire_scroll(self.tag, index);
        let key = ((self.tag as u64) << 24) | index as u64;
        div()
            .id(("md-scroll", key))
            .w(px(width))
            .h(px(height))
            .overflow_x_scroll()
            .overflow_y_hidden()
            .track_scroll(&handle)
            .child(
                div()
                    .flex_none()
                    .w(px(content.0))
                    .h(px(content.1))
                    .child(body),
            )
            .child(ScrollLifecycle {
                id: ("md-scroll-guard", key).into(),
                tag: self.tag,
                item_idx: index,
                generation,
            })
    }
}

/// Maps a pointer position of the window to where the painting under way puts
/// things, which a zoomed window draws under a transformation.
fn from_window(window: &Window) -> impl Fn(Point<Pixels>) -> Point<Pixels> + Copy {
    let inverse = window.transformation().inverse();
    move |at| inverse.map_or(at, |matrix| matrix.transform_logical_point(at))
}

/// Sends what the pointer is over to JavaScript, once the frame is done.
fn send(tag: i32, reports: Vec<Report>, cx: &mut App) {
    if reports.is_empty() {
        return;
    }
    cx.defer(move |cx| {
        let Some(store) = store_handle(tag, cx) else {
            return;
        };
        for (name, payload) in reports {
            store.dispatch_event(tag, name, &payload, cx);
        }
    });
}

/// Numbers the pictures of a view, for each to keep the frame it is on.
struct Pictures {
    tag: i32,
    count: u64,
    /// What a browser paints over one that is selected.
    selection: Hsla,
}

impl Pictures {
    fn id(&mut self) -> ElementId {
        self.count += 1;
        ("md-picture", ((self.tag as u64) << 24) | self.count).into()
    }

    fn push_tint(&self, rects: &[Rect], start: Start, children: &mut Vec<AnyElement>) {
        for rect in rects {
            let tint = place(div(), rect.moved(start.0, start.1)).bg(self.selection);
            children.push(tint.into_any_element());
        }
    }

    /// The images on the lines of `text`, which begins at `at`. The parts of `selected`
    /// that are over one go on top of it.
    fn push_inline(
        &mut self,
        text: &InlineLayout,
        at: Start,
        selected: &mut Vec<Rect>,
        children: &mut Vec<AnyElement>,
    ) {
        let (x, y) = at;
        for (atom, rect) in text.atoms() {
            let AtomKind::Image { source, .. } = &atom.kind else {
                continue;
            };
            children.push(
                place(div(), rect.moved(x, y))
                    .child(
                        source
                            .picture(Default::default(), rect.width, rect.height)
                            .size_full()
                            .id(self.id()),
                    )
                    .into_any_element(),
            );
            if let Some(tint) = cut_out(rect, selected) {
                self.push_tint(&[tint], at, children);
            }
        }
    }

    fn element(&mut self, picture: &LaidOutPicture, start: Start) -> AnyElement {
        let rect = picture.rect.moved(start.0, start.1);
        let mut frame = place(div(), rect).overflow_hidden();
        if picture.radius > 0.0 {
            frame = frame.rounded(px(picture.radius)).overflow_clips_corners();
        }
        let label = picture.label.clone();
        let Some(source) = &picture.source else {
            return frame.child(label).into_any_element();
        };
        frame
            .child(
                source
                    .picture(picture.fit, rect.width, rect.height)
                    .size_full()
                    .with_fallback(move || div().child(label.clone()).into_any_element())
                    .id(self.id()),
            )
            .into_any_element()
    }
}

/// Takes the part over `image` out of the highlight of its line.
fn cut_out(image: Rect, selected: &mut Vec<Rect>) -> Option<Rect> {
    let middle = (image.x + image.width / 2.0, image.y + image.height / 2.0);
    let index = selected
        .iter()
        .position(|rect| rect.contains(middle.0, middle.1))?;
    let whole = selected.swap_remove(index);
    let part = |x: f32, right: f32| Rect {
        x,
        width: right - x,
        ..whole
    };
    let sides = [part(whole.x, image.x), part(image.right(), whole.right())];
    selected.extend(sides.into_iter().filter(|side| side.width > 0.0));
    Some(part(image.x.max(whole.x), image.right().min(whole.right())))
}

fn place(element: gpui::Div, rect: Rect) -> gpui::Div {
    element
        .absolute()
        .left(px(rect.x))
        .top(px(rect.y))
        .w(px(rect.width.max(0.0)))
        .h(px(rect.height.max(0.0)))
}

fn bounds_of(rect: Rect, origin: Point<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        origin + point(px(rect.x), px(rect.y)),
        size(px(rect.width), px(rect.height)),
    )
}

/// The box moved to whole device pixels, as a browser paints one.
fn snapped(rect: Rect, origin: Point<Pixels>) -> Bounds<Pixels> {
    let scale = device_scale();
    let snap = |at: Pixels| px((f32::from(at) * scale).round() / scale);
    let bounds = bounds_of(rect, origin);
    let from = point(snap(bounds.left()), snap(bounds.top()));
    let to = point(snap(bounds.right()), snap(bounds.bottom()));
    Bounds::from_corners(from, to)
}

fn paint_formula(
    laid_out: &LaidOutFormula,
    selected: &[Rect],
    selection: Hsla,
    origin: Point<Pixels>,
    window: &mut Window,
) {
    for rect in selected {
        window.paint_quad(gpui::fill(snapped(*rect, origin), selection));
    }
    let color = hs_color(laid_out.color);
    for (x, y, base) in &laid_out.bases {
        let origin = origin + point(px(*x), px(*y));
        laid_out.formula.paint(base, origin, color, window);
    }
}

fn paint_box(laid_out: &LaidOutBox, origin: Point<Pixels>, window: &mut Window) {
    let has_border = laid_out.border_width > 0.0 && laid_out.border_color >> 24 != 0;
    if laid_out.background >> 24 == 0 && !has_border {
        return;
    }
    window.paint_quad(gpui::quad(
        snapped(laid_out.rect, origin),
        px(laid_out.radius),
        hs_color(laid_out.background),
        px(if has_border {
            laid_out.border_width
        } else {
            0.0
        }),
        hs_color(laid_out.border_color),
        Default::default(),
    ));
}

/// A line under or through text, never thinner than a device pixel.
fn paint_rule(rect: Rect, color: u32, origin: Point<Pixels>, window: &mut Window) {
    let scale = device_scale();
    let mut bounds = bounds_of(rect, origin);
    bounds.origin.y = px((f32::from(bounds.origin.y) * scale).round() / scale);
    window.paint_quad(gpui::fill(bounds, hs_color(color)));
}

fn paint_marker(
    rect: Rect,
    shape: MarkerShape,
    color: Hsla,
    origin: Point<Pixels>,
    window: &mut Window,
) {
    let bounds = snapped(rect, origin);
    let radius = bounds.size.height / 2.0;
    match shape {
        MarkerShape::Disc => window.paint_quad(gpui::fill(bounds, color).corner_radii(radius)),
        MarkerShape::Square => window.paint_quad(gpui::fill(bounds, color)),
        // Its line is centred on the edge of the box, and so between two pixels.
        MarkerShape::Circle => {
            let hairline = 1.0 / device_scale();
            let options = StrokeOptions::tolerance(0.001).with_line_width(hairline);
            let mut line = PathBuilder::default().with_style(PathStyle::Stroke(options));
            let (left, right) = (bounds.left_center(), bounds.right_center());
            line.move_to(left);
            for to in [right, left] {
                line.arc_to(point(radius, radius), px(0.0), false, true, to);
            }
            line.close();
            if let Ok(mut line) = line.build() {
                // Pixels whose middle is on the edge of these bounds would stay empty.
                line.bounds = bounds.dilate(px(hairline));
                window.paint_path(line, color);
            }
        }
    }
}

/// A slice of a chip is round only where the code starts and ends.
fn paint_background(background: &Background<'_>, origin: Point<Pixels>, window: &mut Window) {
    let bounds = snapped(background.rect, origin);
    if background.mark >> 24 != 0 {
        window.paint_quad(gpui::fill(bounds, hs_color(background.mark)));
    }
    let Some(chip) = background.chip else {
        return;
    };
    let end = |is_end: bool, length: f32| px(if is_end { length } else { 0.0 });
    let border = if chip.border_color >> 24 == 0 {
        0.0
    } else {
        border_width(1.0)
    };
    let (left, right) = (
        end(background.is_first, chip.radius),
        end(background.is_last, chip.radius),
    );
    window.paint_quad(gpui::quad(
        bounds,
        Corners {
            top_left: left,
            bottom_left: left,
            top_right: right,
            bottom_right: right,
        },
        hs_color(chip.background),
        Edges {
            top: px(border),
            bottom: px(border),
            left: end(background.is_first, border),
            right: end(background.is_last, border),
        },
        hs_color(chip.border_color),
        Default::default(),
    ));
}

fn paint_glyphs(
    text: &InlineLayout,
    origin: Point<Pixels>,
    (top, bottom): (f32, f32),
    window: &mut Window,
) {
    let mut last = (0, Hsla::default());
    text.for_each_glyph(top, bottom, |glyph| {
        if last.0 != glyph.color {
            last = (glyph.color, hs_color(glyph.color));
        }
        let at = origin + point(px(glyph.x), px(glyph.y));
        let painted = if glyph.is_emoji {
            window.paint_emoji(at, glyph.font, glyph.id, glyph.size)
        } else {
            window.paint_glyph(at, glyph.font, glyph.id, glyph.size, last.1)
        };
        if let Err(error) = painted {
            log::warn!("could not paint a glyph: {error:#}");
        }
    });
}

struct ScrollGuard {
    tag: i32,
    item_idx: usize,
    generation: u64,
}

impl Drop for ScrollGuard {
    fn drop(&mut self) {
        release_scroll(self.tag, self.item_idx, self.generation);
    }
}

struct ScrollLifecycle {
    id: ElementId,
    tag: i32,
    item_idx: usize,
    generation: u64,
}

impl IntoElement for ScrollLifecycle {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ScrollLifecycle {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (window.request_layout(Style::default(), [], cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(global_id) = id {
            window.with_element_state::<ScrollGuard, _>(global_id, |prev, _| {
                let mut guard = prev.unwrap_or_else(|| ScrollGuard {
                    tag: self.tag,
                    item_idx: self.item_idx,
                    generation: self.generation,
                });
                guard.generation = self.generation;
                ((), guard)
            });
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_highlight_of_a_line_goes_on_top_of_its_images() {
        let line = |x: f32, width: f32| Rect {
            x,
            y: 0.0,
            width,
            height: 20.0,
        };
        let image = Rect {
            x: 30.0,
            y: 5.0,
            width: 10.0,
            height: 10.0,
        };

        let mut selected = vec![line(0.0, 100.0)];
        assert_eq!(cut_out(image, &mut selected), Some(line(30.0, 10.0)));
        assert_eq!(selected, [line(0.0, 30.0), line(40.0, 60.0)]);

        let mut beside = vec![line(40.0, 60.0)];
        assert_eq!(cut_out(image, &mut beside), None);
        assert_eq!(beside, [line(40.0, 60.0)]);
    }
}
