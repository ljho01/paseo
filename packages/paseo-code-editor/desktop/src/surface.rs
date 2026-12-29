//! The GPUI view of one editor: when to paint it, how it scrolls, and what the
//! user does to it, which JS decides about.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, point, px, App, Bounds, Context, CursorStyle, DispatchPhase, Entity,
    EntityInputHandler, FocusHandle, Hitbox, HitboxBehavior, InteractiveElement, IntoElement,
    KeyDownEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, ScrollEvent, ScrollOffer, Styled, Subscription, Task,
    TransformationMatrix, UTF16Selection, Window,
};

use react_native_gpui::host_component::shows_scroll_bars;

use crate::composition::{Composed, Composition};
use crate::document::{Document, Geometry, Rect, Size};
use crate::event::{Command, Event, Phase};
use crate::glide::PAGE;
use crate::painter::{paint, Scene};
use crate::registry::{self, EditorId, Shared};
use crate::scrollbar::{contains, expansion, Bar, Fade, Grab};

/// What one line of a mouse wheel scrolls.
const WHEEL_LINE: Pixels = px(40.);
/// How long a press beside a thumb is held before it scrolls on, and how fast.
const PAGING_DELAY: Duration = Duration::from_millis(500);
const PAGES_A_SECOND: f64 = 20.;
/// How long the cursor stays on, and then off.
const BLINK: Duration = Duration::from_millis(600);

pub type Emit = Rc<dyn Fn(Event)>;

pub struct EditorSurface {
    shared: Arc<Shared>,
    emit: Emit,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// How far past `bounds` the editor begins before rounding to device pixels.
    offset: Rc<Cell<Point<Pixels>>>,
    /// What places `bounds` on the window: its zoom.
    placement: Rc<Cell<TransformationMatrix>>,
    focus: Option<Focus>,
    /// The last [`Event::Focus`] sent.
    focused: bool,
    blink: Blink,
    composition: Composition,
    /// The number of the last input sent.
    input: u64,
    /// What JS was last told of the view.
    reported: Option<(Geometry, f64, f32, Range<usize>)>,
    /// The button that went down on the text and has not come up.
    pressed: Option<Pressed>,
    opened: Instant,
    bars: Bars,
    _changes: Task<()>,
}

struct Focus {
    handle: FocusHandle,
    _changes: [Subscription; 3],
}

struct Pressed {
    button: MouseButton,
    /// Where the first move with no button found the pointer since the press.
    unheld_at: Option<Point<Pixels>>,
}

#[derive(Default)]
struct Blink {
    off: bool,
    /// [`Document::moves`] when this blink started.
    moves: u64,
    /// Runs only while there is a cursor to see.
    timer: Option<Task<()>>,
}

#[derive(Default)]
struct Bars {
    held: Option<Grab>,
    paging: Option<Paging>,
    unheld_at: Option<Point<Pixels>>,
    /// The pointer is on the vertical bar, or the horizontal one, and on its thumb.
    pointed: Option<bool>,
    hovered: Option<bool>,
    /// The bar over the text that the pointer reached, and when.
    growing: Option<(bool, Instant)>,
    fade: Fade,
    scroll: (f64, f32),
}

impl Bars {
    /// Returns whether a press on them had been held until now.
    fn release(&mut self) -> bool {
        self.held.take().is_some() | self.paging.take().is_some()
    }

    fn point_at(&mut self, bar: Option<bool>, now: Instant) {
        if self.pointed != bar {
            self.fade.touch(now);
        }
        self.pointed = bar;
        if let Some(vertical) = bar {
            if self.growing.is_none_or(|(growing, _)| growing != vertical) {
                self.growing = Some((vertical, now));
            }
        }
    }

    /// How visible bars over the text are, between 0 and 1.
    fn strength(&self, now: Instant) -> f32 {
        if self.held.is_some() || self.paging.is_some() || self.pointed.is_some() {
            1.
        } else {
            self.fade.opacity(now)
        }
    }
}

/// A press beside a thumb, which scrolls on after a while until the thumb is at
/// the pointer.
struct Paging {
    vertical: bool,
    forward: bool,
    at: (f32, f32),
    /// Up to when it has scrolled.
    until: Instant,
}

impl Paging {
    fn go_on(&mut self, document: &mut Document, now: Instant) {
        let passed = now.saturating_duration_since(self.until);
        let (x, y) = self.at;
        let Some(bar) = document.bar(self.vertical) else {
            return;
        };
        if passed.is_zero() {
            return;
        }
        self.until = now;
        let page = bar.page(x, y) - bar.offset();
        if !bar.has(x, y) || bar.is_on_thumb(x, y) || (page > 0.) != self.forward {
            return;
        }
        let by = page * PAGES_A_SECOND * passed.as_secs_f64();
        if self.vertical {
            document.scroll_by(0., by);
        } else {
            document.scroll_by(by as f32, 0.);
        }
    }
}

impl EditorSurface {
    /// `shared` is the editor with number `id`.
    pub fn new(
        id: EditorId,
        shared: Arc<Shared>,
        emit: Emit,
        offset: Rc<Cell<Point<Pixels>>>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(move |_, _| registry::detach(id)).detach();
        let changes = shared.changes.clone();
        let task = cx.spawn(async move |surface, cx| {
            while changes.recv().await.is_ok() {
                if surface.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        EditorSurface {
            shared,
            emit,
            bounds: Rc::default(),
            offset,
            placement: Rc::default(),
            focus: None,
            focused: false,
            blink: Blink::default(),
            composition: Composition::default(),
            input: 0,
            reported: None,
            pressed: None,
            opened: cx.background_executor().now(),
            bars: Bars::default(),
            _changes: task,
        }
    }

    /// Follows `handle`: keys go to the editor while it has focus.
    pub fn track_focus(
        &mut self,
        handle: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .focus
            .as_ref()
            .is_some_and(|focus| focus.handle == *handle)
        {
            return;
        }
        let changes = [
            cx.on_focus(handle, window, Self::focus_changed),
            cx.on_blur(handle, window, Self::focus_changed),
            cx.observe_window_activation(window, Self::focus_changed),
        ];
        self.focus = Some(Focus {
            handle: handle.clone(),
            _changes: changes,
        });
        // This is called while painting, when a view cannot mark itself dirty.
        // The handle may already have focus, which no subscription will report.
        cx.defer_in(window, Self::focus_changed);
    }

    fn focus_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_focus = self
            .focus
            .as_ref()
            .is_some_and(|focus| focus.handle.is_focused(window));
        let focused = has_focus && window.is_window_active();
        if !focused {
            self.end_composition(window, cx);
        }
        if focused != self.focused {
            self.focused = focused;
            (self.emit)(Event::Focus { focused });
        }
        cx.notify();
    }

    fn next_input(&mut self) -> u64 {
        self.input += 1;
        self.input
    }

    /// Keeps what an input method is composing as it is, and has it forget that,
    /// so that it comes before whatever the user does next.
    pub fn end_composition(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.composition.is_active() {
            return;
        }
        let composed = self.composed();
        let text = composed.and_then(|composed| {
            let marked = composed.marked.clone()?;
            self.shared
                .with(|document| composed.slice(document, marked).0)
        });
        self.type_text(None, &text.unwrap_or_default(), cx);
        if let Some(focus) = &self.focus {
            window.notify_text_input_changed(&focus.handle);
        }
    }

    fn composed(&mut self) -> Option<Composed> {
        let composition = &mut self.composition;
        self.shared.with(|document| composition.read(document))
    }

    fn type_text(&mut self, replaces: Option<Range<usize>>, text: &str, cx: &mut Context<Self>) {
        let input = self.next_input();
        self.composition.commit(input, replaces.clone(), text);
        (self.emit)(Event::Text {
            input,
            text: text.to_string(),
            composing: false,
            selected: None,
            replaces: replaces.map(|range| (range.start, range.end)),
        });
        cx.notify();
    }

    pub fn key_down(&self, event: &KeyDownEvent) {
        (self.emit)(Event::Key {
            key: event.keystroke.key.clone(),
            text: event.keystroke.key_char.clone(),
            repeat: event.is_held,
            held: event.keystroke.modifiers.into(),
        });
    }

    pub fn run(&self, command: Command, cx: &mut Context<Self>) {
        let text = (command == Command::Paste)
            .then(|| cx.read_from_clipboard().and_then(|item| item.text()))
            .flatten();
        (self.emit)(Event::Command { command, text });
    }

    pub fn text_dropped(&self, text: &str, at: Point<Pixels>) {
        let (x, y) = self.local(at);
        (self.emit)(Event::Drop {
            text: text.to_string(),
            x,
            y,
        });
    }

    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        let inverse = self.placement.get().inverse();
        let position = inverse.map_or(position, |matrix| matrix.transform_logical_point(position));
        let at = position - self.bounds.get().origin;
        (f32::from(at.x), f32::from(at.y))
    }

    fn zoom(&self) -> f32 {
        self.placement.get().rotation_scale[0][0]
    }

    fn bar(&self, vertical: bool) -> Option<Bar> {
        self.shared
            .with(|document| document.bar(vertical))
            .flatten()
    }

    /// The scrollbar at a point, if it can be used: one over the text only while it
    /// shows.
    fn bar_at(&self, x: f32, y: f32, now: Instant) -> Option<Bar> {
        let classic = self
            .shared
            .with(|document| document.classic_scrollbars())
            .unwrap_or_default();
        if !classic && self.bars.strength(now) == 0. {
            return None;
        }
        [true, false]
            .into_iter()
            .filter_map(|vertical| self.bar(vertical))
            .find(|bar| bar.has(x, y))
    }

    fn scroll_along(&mut self, vertical: bool, offset: f64, cx: &mut Context<Self>) {
        self.shared.with(|document| {
            let (top, left) = document.scroll();
            if vertical {
                document.scroll_to(offset, left)
            } else {
                document.scroll_to(top, offset as f32)
            }
        });
        cx.notify();
    }

    /// Where the editor stands as a scroll container of the window, whose pixels the
    /// lengths are in.
    fn scroll_offer(&self, key: usize, under_pointer: bool) -> Option<ScrollOffer> {
        let zoom = self.zoom();
        self.shared.with(|document| {
            let ((top, left), furthest) = (document.scroll(), document.furthest_scroll());
            ScrollOffer {
                key,
                under_pointer,
                scrolls: point(true, true),
                offset: point(px(-left * zoom), px(-top as f32 * zoom)),
                max: point(px(furthest.1 * zoom), px(furthest.0 as f32 * zoom)),
                prevents_default: false,
            }
        })
    }

    fn scrolled(&mut self, by: Point<Pixels>, cx: &mut Context<Self>) {
        let by = by.map(|length| f32::from(length) / self.zoom());
        let moved = self
            .shared
            .with(|document| document.scroll_by(-by.x, -f64::from(by.y)));
        if moved == Some(true) {
            cx.notify();
        }
    }

    fn mouse(
        &self,
        phase: Phase,
        at: Point<Pixels>,
        button: MouseButton,
        clicks: usize,
        held: Modifiers,
        cx: &App,
    ) {
        let time = cx.background_executor().now() - self.opened;
        let (x, y) = self.local(at);
        (self.emit)(Event::Mouse {
            phase,
            x,
            y,
            button: match button {
                MouseButton::Left => 0,
                MouseButton::Middle => 1,
                MouseButton::Right => 2,
                MouseButton::Navigate(_) => return,
            },
            clicks,
            time: time.as_millis() as u64,
            held: held.into(),
        });
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = self.local(event.position);
        let now = cx.background_executor().now();
        if event.button == MouseButton::Left {
            if let Some(bar) = self.bar_at(x, y, now) {
                if bar.is_on_thumb(x, y) {
                    self.bars.held = Some(bar.grab(x, y));
                    self.bars.unheld_at = None;
                } else {
                    let by = bar.page(x, y) - bar.offset();
                    let (left, top) = if bar.vertical { (0., by) } else { (by, 0.) };
                    self.shared
                        .with(|document| document.glide_by(left, top, PAGE, now));
                    self.bars.paging = Some(Paging {
                        vertical: bar.vertical,
                        forward: by > 0.,
                        at: (x, y),
                        until: now + PAGING_DELAY,
                    });
                    self.bars.unheld_at = None;
                }
                // A press on a scrollbar leaves the keyboard where it is.
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        if self.pressed.is_some() {
            self.release(event.position, event.modifiers, cx);
        }
        self.end_composition(window, cx);
        let gutter = self.shared.with(|document| document.geometry().gutter);
        if gutter.is_some_and(|gutter| x < gutter) {
            // The line numbers are no part of what the keyboard can be in.
            window.prevent_default();
            window.blur(cx);
            cx.stop_propagation();
            return;
        }
        // Core focuses the node for a left press only.
        if let Some(focus) = &self.focus {
            window.focus(&focus.handle, cx);
        }
        self.pressed = Some(Pressed {
            button: event.button,
            unheld_at: None,
        });
        self.mouse(
            Phase::Down,
            event.position,
            event.button,
            event.click_count,
            event.modifiers,
            cx,
        );
    }

    fn mouse_moved(&mut self, event: &MouseMoveEvent, over: bool, cx: &mut Context<Self>) {
        let (x, y) = self.local(event.position);
        // After a layout the renderer replays where it last saw the pointer, with
        // no button. Only a pointer that moves on from there has let go.
        let gone = |unheld_at: &mut Option<Point<Pixels>>| {
            event.pressed_button.is_none()
                && *unheld_at.get_or_insert(event.position) != event.position
        };
        if let Some(paging) = &mut self.bars.paging {
            paging.at = (x, y);
            if gone(&mut self.bars.unheld_at) {
                self.bars.paging = None;
            }
            return;
        }
        if let Some(grab) = self.bars.held {
            if gone(&mut self.bars.unheld_at) {
                self.bars.held = None;
                cx.notify();
            } else if event.pressed_button.is_some() {
                if let Some(bar) = self.bar(grab.vertical) {
                    self.scroll_along(grab.vertical, bar.drag(grab, x, y), cx);
                }
            }
            return;
        }
        if let Some(pressed) = &mut self.pressed {
            if gone(&mut pressed.unheld_at) {
                self.release(event.position, event.modifiers, cx);
            } else if event.pressed_button.is_some() {
                let button = pressed.button;
                self.mouse(Phase::Move, event.position, button, 0, event.modifiers, cx);
            }
            return;
        }
        let now = cx.background_executor().now();
        let bar = self.bar_at(x, y, now).filter(|_| over);
        let hovered = bar.filter(|bar| bar.is_on_thumb(x, y));
        let (pointed, hovered) = (bar.map(|it| it.vertical), hovered.map(|it| it.vertical));
        if (self.bars.pointed, self.bars.hovered) != (pointed, hovered) {
            self.bars.point_at(pointed, now);
            self.bars.hovered = hovered;
            cx.notify();
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if event.button == MouseButton::Left && self.bars.release() {
            cx.notify();
            return;
        }
        let held = self.pressed.as_ref().map(|pressed| pressed.button);
        if held == Some(event.button) {
            self.release(event.position, event.modifiers, cx);
        }
    }

    fn release(&mut self, at: Point<Pixels>, held: Modifiers, cx: &App) {
        if let Some(pressed) = self.pressed.take() {
            self.mouse(Phase::Up, at, pressed.button, 0, held, cx);
        }
    }

    fn blink(&mut self, moves: u64, shows: bool, cx: &mut Context<Self>) {
        if !shows {
            self.blink = Blink::default();
            return;
        }
        if self.blink.timer.is_some() && self.blink.moves == moves {
            return;
        }
        let timer = cx.spawn(async move |surface, cx| loop {
            cx.background_executor().timer(BLINK).await;
            let toggled = surface.update(cx, |surface: &mut EditorSurface, cx| {
                surface.blink.off = !surface.blink.off;
                cx.notify();
            });
            if toggled.is_err() {
                break;
            }
        });
        self.blink = Blink {
            off: false,
            moves,
            timer: Some(timer),
        };
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.bounds.set(bounds);
        self.placement.set(window.transformation());
        let size = bounds.size;
        let scale = window.scale_factor();
        let zoom = scale / window.display_scale_factor();
        let now = cx.background_executor().now();
        let shared = self.shared.clone();
        shared.with(|document| {
            document.resize(Size {
                width: size.width.into(),
                height: size.height.into(),
                scale,
                zoom,
                classic_scrollbars: shows_scroll_bars(),
            });
            // JS gave up the composition, by replacing the text for one.
            let forgotten =
                self.composition.is_active() && self.composition.read(document).marked.is_none();
            if forgotten {
                self.composition.finish();
                if let Some(focus) = &self.focus {
                    window.notify_text_input_changed(&focus.handle);
                }
            }
            if let Some(paging) = &mut self.bars.paging {
                paging.go_on(document, now);
            }
            if document.glide(now) || self.bars.paging.is_some() {
                window.request_animation_frame();
            }
            let scroll = document.scroll();
            if self.bars.scroll != scroll {
                self.bars.scroll = scroll;
                self.bars.fade.touch(now);
            }
            let classic = document.classic_scrollbars();
            let strength = if classic { 1. } else { self.bars.strength(now) };
            if strength == 0. {
                self.bars.growing = None;
            }
            let growing = self.bars.growing;
            let growing = growing.map(|(vertical, since)| (vertical, expansion(since, now)));
            let grows = growing.is_some_and(|(_, expansion)| expansion < 1.);
            if !classic && (0. < strength && self.bars.pointed.is_none() || grows) {
                window.request_animation_frame();
            }
            let scene = Scene {
                focused: self.focused,
                cursor_on: !self.blink.off,
                bars: strength,
                active_bar: self
                    .bars
                    .held
                    .map(|grab| grab.vertical)
                    .or(self.bars.hovered),
                growing_bar: growing,
                marked: self.composition.read(document).marked,
                offset: self.offset.get(),
            };
            paint(document, &scene, bounds.origin, window, cx);
            self.report(document);
        });
    }

    fn report(&mut self, document: &Document) {
        let (top, left) = document.scroll();
        let view = (*document.geometry(), top, left, document.shown());
        if self.reported.as_ref() != Some(&view) {
            self.reported = Some(view);
            (self.emit)(Event::Viewport);
        }
    }

    fn cursor_style(&self, at: Point<Pixels>, now: Instant) -> CursorStyle {
        let (x, y) = self.local(at);
        if self.bars.held.is_some() || self.bar_at(x, y, now).is_some() {
            return CursorStyle::Arrow;
        }
        let text = self.shared.with(|document| {
            let geometry = document.geometry();
            let text = Rect {
                left: geometry.gutter,
                top: 0.,
                right: geometry.client_width,
                bottom: geometry.client_height,
            };
            contains(&text, x, y)
        });
        if text == Some(true) || self.pressed.is_some() {
            CursorStyle::IBeam
        } else {
            CursorStyle::Arrow
        }
    }
}

impl Render for EditorSurface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (moves, blinks) = self
            .shared
            .with(|document| (document.moves, document.config().editable))
            .unwrap_or_default();
        self.blink(moves, blinks && self.focused, cx);
        let surface = cx.entity();
        div()
            .size_full()
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, cx| {
                        let now = cx.background_executor().now();
                        surface.update(cx, |surface, cx| surface.paint(bounds, window, cx));
                        let style = surface.read(cx).cursor_style(window.mouse_position(), now);
                        window.set_cursor_style(style, &hitbox);
                        follow_wheel(&surface, hitbox.clone(), window);
                        follow_pointer(surface, hitbox, window);
                    },
                )
                .size_full(),
            )
    }
}

/// Takes the editor's part of what the wheel scrolls. Called while painting, for one
/// frame.
fn follow_wheel(surface: &Entity<EditorSurface>, hitbox: Hitbox, window: &mut Window) {
    let surface = surface.downgrade();
    let key = surface.entity_id().as_u64() as usize;
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx: &mut App| {
        if phase == DispatchPhase::Capture {
            let over = hitbox.should_handle_scroll(window);
            let offer = surface.update(cx, |surface, _| surface.scroll_offer(key, over));
            if let Ok(Some(offer)) = offer {
                window.offer_scroll(event, offer);
            }
        } else if let Some(taken) = window.take_scroll(event, key) {
            let by = taken.delta.pixel_delta(WHEEL_LINE);
            let _ = surface.update(cx, |surface, cx| surface.scrolled(by, cx));
        }
    });
}

/// Follows a drag and its release wherever the pointer goes in the window. Called
/// while painting, for one frame.
fn follow_pointer(surface: Entity<EditorSurface>, hitbox: Hitbox, window: &mut Window) {
    let moved = surface.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx: &mut App| {
        if phase == DispatchPhase::Capture {
            let over = hitbox.is_hovered(window);
            moved.update(cx, |surface, cx| surface.mouse_moved(event, over, cx));
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx: &mut App| {
        if phase == DispatchPhase::Capture {
            surface.update(cx, |surface, cx| surface.mouse_up(event, cx));
        }
    });
}

impl EntityInputHandler for EditorSurface {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let composed = self.composed()?;
        let (text, range) = self
            .shared
            .with(|document| composed.slice(document, range))?;
        *adjusted = Some(range);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let composed = self.composed()?;
        Some(UTF16Selection {
            range: composed.selected,
            reversed: composed.reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let marked = self
            .shared
            .with(|document| self.composition.marked(document));
        marked.flatten()
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.composition.is_active() {
            return;
        }
        let text = self.composed().and_then(|composed| {
            let marked = composed.marked.clone()?;
            self.shared
                .with(|document| composed.slice(document, marked).0)
        });
        self.type_text(None, &text.unwrap_or_default(), cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.and_then(|range| self.in_document(range));
        self.type_text(range, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.and_then(|range| self.in_document(range));
        if text.is_empty() && !self.composition.is_active() && range.is_none() {
            return;
        }
        let input = self.next_input();
        self.composition
            .mark(input, range.clone(), text, selected.clone());
        (self.emit)(Event::Text {
            input,
            text: text.to_string(),
            composing: true,
            selected: selected.map(|range| (range.start, range.end)),
            replaces: range.map(|range| (range.start, range.end)),
        });
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let composed = self.composed()?;
        let (from, to) = self.shared.with(|document| {
            let from = document.coords_at(composed.in_document(range.start), 1)?;
            let to = document.coords_at(composed.in_document(range.end), -1)?;
            Some((from, to))
        })??;
        let origin = self.bounds.get().origin;
        let right = if to.top == from.top {
            to.left
        } else {
            from.left
        };
        let on_window = |x, y| {
            let corner = origin + point(px(x), px(y));
            self.placement.get().transform_logical_point(corner)
        };
        Some(Bounds::from_corners(
            on_window(from.left, from.top),
            on_window(right.max(from.left), from.bottom),
        ))
    }

    /// Vim's commands are keys, not text.
    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        let takes = |document: &mut Document| document.config().editable && !document.keys.modal;
        self.shared.with(takes).unwrap_or_default()
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (x, y) = self.local(at);
        let offset = self.shared.with(|document| document.offset_at(x, y))??;
        Some(offset.0)
    }
}

impl EditorSurface {
    /// Where a range that the input method knows is in the text that JS has, unless
    /// it is what would be replaced anyway.
    fn in_document(&mut self, range: Range<usize>) -> Option<Range<usize>> {
        let composed = self.composed()?;
        if composed.marked.as_ref() == Some(&range) {
            return None;
        }
        Some(composed.in_document(range.start)..composed.in_document(range.end))
    }
}

#[cfg(test)]
mod tests;
