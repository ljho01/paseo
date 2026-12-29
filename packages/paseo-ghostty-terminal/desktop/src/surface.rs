//! The GPUI view of one session: when to repaint it, and what happens to it. The
//! painter decides how it looks.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    canvas, div, px, size, Bounds, Context, EntityInputHandler, EventEmitter, FocusHandle,
    HitboxBehavior, InteractiveElement, IntoElement, Modifiers, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollDelta, ScrollEvent, Styled,
    Subscription, Task, TransformationMatrix, UTF16Selection, Window,
};
use paseo_ghostty_vt::{CursorPosition, MouseButton};

use crate::composition::Composition;
use crate::input::{select_word, Action, Mouse, Platform, Wheel};
use crate::links::{Hover, LinkTarget};
use crate::painter::{cursor_mark, FontSpec, Painter, Prepared};
use crate::scrollbar;
use crate::session::{HoldId, SessionRegistry, TerminalSession, Viewer, FIND_LIMIT};
use pointing::follow_pointer;
use scrolling::{follow_wheel, Scrolling};

mod pointing;
mod scrolling;

/// The shortest time between two repaints of a view, however fast output arrives.
pub const WAKE_INTERVAL: Duration = Duration::from_millis(4);
/// How long a program's unfinished frame (DEC 2026) is held back, so that one
/// that crashed mid-frame cannot freeze the view.
pub const SYNC_TIMEOUT: Duration = Duration::from_secs(1);
/// How long the cursor stays on, and then off.
pub const BLINK_INTERVAL: Duration = Duration::from_millis(600);
/// How often a drag past the top or bottom scrolls another row.
pub const AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(50);
/// The shortest time between two questions to JS about links.
pub const LINK_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Debug)]
pub enum SurfaceEvent {
    /// Whether the terminal now has the keyboard: its node has focus in the
    /// active window.
    Focused(bool),
    Wheel(Wheel),
    Mouse(Mouse),
    /// Whether the frame last painted has anything selected.
    Selection(bool),
    /// Typed through the platform's input method, not as a key press.
    Text(String),
    /// An input method began to compose text at the cursor.
    Composing,
    Find(FindResult),
    /// The text of the line under the pointer, for JS to look for links in.
    /// [`TerminalSurface::set_links`] takes the answer, with the same `line`.
    FindLinks {
        line: i32,
        text: String,
    },
    /// The user clicked a link.
    OpenLink {
        target: LinkTarget,
        /// Command or Control was held.
        aside: bool,
    },
}

/// How far find has come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindResult {
    /// The selected match, counted from the oldest.
    pub index: Option<usize>,
    pub count: usize,
    /// There are more matches than are counted.
    pub limited: bool,
    /// The selected match is where the find field covers it.
    pub covered: bool,
}

pub struct TerminalSurface {
    viewer: Viewer,
    presented: bool,
    painter: Painter,
    /// The last frame laid out, painted again while the view is hidden.
    frame: Option<Prepared>,
    /// Where the grid was last painted.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// What places `bounds` on the window: its zoom.
    placement: Rc<Cell<TransformationMatrix>>,
    /// The timeout on the unfinished frame the view is waiting for.
    hold: Option<Hold>,
    blink: Blink,
    focus: Option<Focus>,
    /// The last [`SurfaceEvent::Focused`] sent.
    focused: bool,
    /// Whether the terminal has had the keyboard or a program its alternate screen.
    /// As in xterm.js, there is no cursor before.
    has_cursor: bool,
    /// The mouse button that went down on the grid and has not come up.
    pressed: Option<Pressed>,
    /// The last [`SurfaceEvent::Selection`] sent.
    has_selection: bool,
    composition: Composition,
    /// Keeps the grid clear of the scrollbar.
    has_scrollbar: bool,
    scrolling: Scrolling,
    hover: Hover,
    /// Runs for [`LINK_INTERVAL`] after a question about links.
    link_pause: Option<Task<()>>,
    /// The link that the left button went down on.
    pressed_link: Option<LinkTarget>,
    /// The width and height of the find field, at the top right.
    find_field: (f32, f32),
    /// The last [`SurfaceEvent::Find`] sent.
    find: FindResult,
    _wakeups: Task<()>,
}

struct Pressed {
    button: MouseButton,
    /// Where the pointer last was.
    at: Point<Pixels>,
    modifiers: Modifiers,
    /// Where the first move with no button found the pointer since the press.
    unheld_at: Option<Point<Pixels>>,
    /// Runs while the left button is down.
    _autoscroll: Option<Task<()>>,
}

struct Hold {
    id: HoldId,
    _timeout: Task<()>,
}

struct Blink {
    on: bool,
    /// Where the cursor was when this blink started.
    at: Option<CursorPosition>,
    /// Runs only while there is a blinking cursor to see.
    timer: Option<Task<()>>,
}

struct Focus {
    handle: FocusHandle,
    _changes: [Subscription; 3],
}

impl EventEmitter<SurfaceEvent> for TerminalSurface {}

impl TerminalSurface {
    pub fn new(
        registry: &Arc<SessionRegistry>,
        session_id: &str,
        presented: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let (viewer, wakeups) = registry.attach(session_id, presented);
        cx.on_release(|surface, cx| {
            for picture in surface.painter.take_unused_pictures([]) {
                cx.drop_image(picture, None);
            }
        })
        .detach();
        let task = cx.spawn(async move |surface, cx| {
            while wakeups.recv().await.is_ok() {
                cx.background_executor().timer(WAKE_INTERVAL).await;
                // The repaint below covers anything that arrived meanwhile.
                let _ = wakeups.try_recv();
                if surface.update(cx, TerminalSurface::wake).is_err() {
                    break;
                }
            }
        });
        TerminalSurface {
            viewer,
            presented,
            painter: Painter::default(),
            frame: None,
            bounds: Rc::default(),
            placement: Rc::new(Cell::new(TransformationMatrix::unit())),
            hold: None,
            blink: Blink {
                on: true,
                at: None,
                timer: None,
            },
            focus: None,
            focused: false,
            has_cursor: false,
            pressed: None,
            has_selection: false,
            composition: Composition::default(),
            has_scrollbar: false,
            scrolling: Scrolling::default(),
            hover: Hover::default(),
            link_pause: None,
            pressed_link: None,
            find_field: (0., 0.),
            find: FindResult::default(),
            _wakeups: task,
        }
    }

    pub fn session_id(&self) -> &str {
        self.viewer.session_id()
    }

    pub fn session(&self) -> &Arc<TerminalSession> {
        self.viewer.session()
    }

    /// The size of a cell of the grid last painted.
    #[cfg(test)]
    pub fn cell(&self) -> gpui::Size<Pixels> {
        let metrics = self.frame.as_ref().expect("a painted frame").metrics();
        size(metrics.cell_width, metrics.line_height)
    }

    pub fn set_presented(&mut self, presented: bool, cx: &mut Context<Self>) {
        self.presented = presented;
        self.viewer.set_presented(presented);
        if !presented {
            if let Some(text) = self.composition.take() {
                cx.emit(SurfaceEvent::Text(text));
            }
            self.blink.stop();
            self.hold = None;
            // A hidden view hears no release. The button stays held until the
            // pointer comes back without it, but nothing scrolls meanwhile.
            if let Some(pressed) = &mut self.pressed {
                pressed._autoscroll = None;
            }
            self.hover.leave();
            self.scrolling = Scrolling::default();
        }
    }

    pub fn set_font(&mut self, font: FontSpec, cx: &mut Context<Self>) {
        if self.painter.set_font(font) {
            cx.notify();
        }
    }

    pub fn set_scrollbar(&mut self, has_scrollbar: bool) {
        self.has_scrollbar = has_scrollbar;
    }

    /// Says how big the find field is, for [`FindResult::covered`].
    pub fn set_find_field(&mut self, width: f32, height: f32, cx: &mut Context<Self>) {
        self.find_field = (width, height);
        cx.notify();
    }

    /// The columns and rows that fit whole in `bounds`, or `None` if not one
    /// cell does.
    pub fn grid(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Option<(u16, u16)> {
        let metrics = self.painter.metrics(window);
        // A box sized to an exact number of cells must not lose one to rounding.
        let count = |length: Pixels, cell: Pixels| (length / cell + 0.001) as u16;
        let lane = px(if self.has_scrollbar {
            scrollbar::WIDTH
        } else {
            0.
        });
        let cols = count(bounds.size.width - lane, metrics.cell_width);
        let rows = count(bounds.size.height, metrics.line_height);
        (cols > 0 && rows > 0).then_some((cols, rows))
    }

    /// Follows `handle`: the terminal has the keyboard while it does.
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

    fn has_keyboard(&self, window: &Window) -> bool {
        window.is_window_active()
            && self
                .focus
                .as_ref()
                .is_some_and(|focus| focus.handle.is_focused(window))
    }

    /// Takes what an input method is composing as the text to type, and has the
    /// input method forget it. What was typed so far goes to the program before
    /// anything the user does next.
    pub fn end_composition(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<String> {
        let text = self.composition.take()?;
        cx.notify();
        if let Some(focus) = &self.focus {
            window.notify_text_input_changed(&focus.handle);
        }
        Some(text)
    }

    fn type_composition(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(text) = self.end_composition(window, cx) {
            cx.emit(SurfaceEvent::Text(text));
        }
    }

    fn focus_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_focus = |focus: &Focus| focus.handle.is_focused(window);
        // The platform ends a composition itself when the window loses the
        // keyboard.
        if !self.focus.as_ref().is_some_and(has_focus) {
            self.type_composition(window, cx);
        }
        let focused = self.has_keyboard(window);
        if focused != self.focused {
            self.focused = focused;
            self.has_cursor |= focused;
            cx.emit(SurfaceEvent::Focused(focused));
        }
        cx.notify();
    }

    /// A window position as the grid has it, and the cells it is measured in.
    /// `None` before there is a grid.
    fn mouse(
        &self,
        action: Action,
        position: Point<Pixels>,
        modifiers: Modifiers,
        cx: &Context<Self>,
    ) -> Option<Mouse> {
        let metrics = self.frame.as_ref()?.metrics();
        Some(Mouse {
            action,
            modifiers,
            position: self.on_grid(position),
            cell: size(metrics.cell_width, metrics.line_height),
            scale: metrics.scale,
            time: cx.background_executor().now(),
        })
    }

    fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(Mouse {
            position,
            cell,
            scale,
            ..
        }) = self.mouse(Action::Move, event.position, event.modifiers, cx)
        else {
            return;
        };
        cx.emit(SurfaceEvent::Wheel(Wheel {
            delta: event.delta,
            zoom: self.zoom(),
            modifiers: event.modifiers,
            position,
            cell,
            scale,
        }));
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = button(event.button) else {
            return;
        };
        let action = Action::Down {
            button,
            clicks: event.click_count,
        };
        let Some(mouse) = self.mouse(action, event.position, event.modifiers, cx) else {
            return;
        };
        // One button is followed at a time, so another press ends this one.
        if let Some(held) = &self.pressed {
            let (at, modifiers) = (held.at, held.modifiers);
            self.release(at, modifiers, cx);
        }
        self.type_composition(window, cx);
        // Core focuses the node for a left press only.
        if let Some(focus) = &self.focus {
            window.focus(&focus.handle, cx);
        }
        if self.press_scrollbar(event, cx) {
            return;
        }
        self.point_at(event.position, true, cx);
        let menu = button == MouseButton::Right
            || (Platform::CURRENT == Platform::Mac && event.modifiers.control);
        if menu {
            // Now, and not with the event below: the menu asks for the selected
            // text before that arrives.
            select_word(self.session(), &mouse, self.link());
        }
        self.pressed_link = self
            .link_target()
            .filter(|_| button == MouseButton::Left && !menu);
        let autoscroll = (button == MouseButton::Left).then(|| Self::autoscroll(cx));
        self.pressed = Some(Pressed {
            button,
            at: event.position,
            modifiers: event.modifiers,
            unheld_at: None,
            _autoscroll: autoscroll,
        });
        cx.emit(SurfaceEvent::Mouse(mouse));
    }

    /// `over` says whether the pointer is over the grid and nothing covers it.
    fn mouse_moved(&mut self, event: &MouseMoveEvent, over: bool, cx: &mut Context<Self>) {
        self.point_at(event.position, over, cx);
        let pressed = event.pressed_button.is_some();
        self.point_at_scrollbar(event.position, over, pressed, cx);
        let selects = over && !self.holds_scrollbar();
        match &mut self.pressed {
            // The release went to another window or a menu, unless this is the
            // renderer: after a layout it replays where it last saw the pointer
            // with no button, which stays put while one is held. Only a pointer
            // that moves on from there has let go.
            Some(pressed) if event.pressed_button.is_none() => {
                if *pressed.unheld_at.get_or_insert(event.position) == event.position {
                    return;
                }
                self.release(event.position, event.modifiers, cx);
            }
            Some(pressed) => {
                pressed.at = event.position;
                pressed.modifiers = event.modifiers;
            }
            None if !selects => return,
            None => {}
        }
        if let Some(mouse) = self.mouse(Action::Move, event.position, event.modifiers, cx) {
            cx.emit(SurfaceEvent::Mouse(mouse));
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if event.button == gpui::MouseButton::Left && self.drop_scrollbar(cx) {
            return;
        }
        let held = self.pressed.as_ref().map(|pressed| pressed.button);
        if held.is_none() || held != button(event.button) {
            return;
        }
        self.point_at(event.position, true, cx);
        let link = self.pressed_link.take();
        self.release(event.position, event.modifiers, cx);
        if let Some(target) = link.filter(|link| self.link_target().as_ref() == Some(link)) {
            cx.emit(SurfaceEvent::OpenLink {
                target,
                aside: event.modifiers.platform || event.modifiers.control,
            });
        }
    }

    fn release(&mut self, position: Point<Pixels>, modifiers: Modifiers, cx: &mut Context<Self>) {
        let Some(Pressed { button, .. }) = self.pressed.take() else {
            return;
        };
        if let Some(mouse) = self.mouse(Action::Up { button }, position, modifiers, cx) {
            cx.emit(SurfaceEvent::Mouse(mouse));
        }
    }

    fn autoscroll(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |surface, cx| loop {
            cx.background_executor().timer(AUTOSCROLL_INTERVAL).await;
            let ticked = surface.update(cx, |surface, cx| {
                let Some(pressed) = &surface.pressed else {
                    return;
                };
                let (at, modifiers) = (pressed.at, pressed.modifiers);
                if let Some(mouse) = surface.mouse(Action::Autoscroll, at, modifiers, cx) {
                    cx.emit(SurfaceEvent::Mouse(mouse));
                }
            });
            if ticked.is_err() {
                break;
            }
        })
    }

    fn report_find(&mut self, cx: &mut Context<Self>) {
        let found = self.frame.as_ref().and_then(|frame| {
            let found = frame.found()?;
            let from_oldest = |selected: usize| found.total.checked_sub(selected + 1);
            Some(FindResult {
                index: found
                    .selected
                    .and_then(from_oldest)
                    .filter(|index| *index < FIND_LIMIT),
                count: found.total.min(FIND_LIMIT),
                limited: found.total >= FIND_LIMIT,
                covered: frame.match_is_in_corner(self.bounds.get(), self.find_field),
            })
        });
        let result = found.unwrap_or_default();
        if std::mem::replace(&mut self.find, result) != result {
            cx.emit(SurfaceEvent::Find(result));
        }
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        if !self.viewer.claim_repaint() {
            return;
        }
        let held = self.viewer.render_hold();
        // Nothing new can show while the same hold lasts.
        if held.is_some() && held == self.hold.as_ref().map(|hold| hold.id) {
            return;
        }
        self.hold = held.map(|id| Hold::time(id, cx));
        cx.notify();
    }
}

fn button(button: gpui::MouseButton) -> Option<MouseButton> {
    match button {
        gpui::MouseButton::Left => Some(MouseButton::Left),
        gpui::MouseButton::Middle => Some(MouseButton::Middle),
        gpui::MouseButton::Right => Some(MouseButton::Right),
        gpui::MouseButton::Navigate(_) => None,
    }
}

/// The input method's view of the terminal: somewhere to type, with nothing to
/// read back but the text it is composing.
impl EntityInputHandler for TerminalSurface {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let (text, range) = self.composition.slice(range);
        *adjusted = Some(range);
        (!text.is_empty()).then(|| text.to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.composition.selected(),
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.composition.marked()
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.composition.take() {
            cx.emit(SurfaceEvent::Text(text));
            cx.notify();
        }
    }

    /// Only composed text can be replaced: the program has the rest.
    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composition.take().is_some() {
            cx.notify();
        }
        cx.emit(SurfaceEvent::Text(text.to_string()));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composition.is_empty() && !text.is_empty() {
            cx.emit(SurfaceEvent::Composing);
        }
        self.composition.replace(range, text, selected);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let frame = self.frame.as_ref()?;
        let grid = self.bounds.get();
        let (before, _) = self.composition.slice(0..range.start);
        let (through, _) = self.composition.slice(0..range.end.max(range.start));
        let mut bounds = frame.preedit_bounds(grid, through, window)?;
        if !before.is_empty() {
            let start = frame.preedit_bounds(grid, before, window)?.right();
            bounds = Bounds::from_corners(
                Point::new(start.min(bounds.right()), bounds.top()),
                bounds.bottom_right(),
            );
        }
        let on_window = |corner| self.placement.get().transform_logical_point(corner);
        Some(Bounds::from_corners(
            on_window(bounds.origin),
            on_window(bounds.bottom_right()),
        ))
    }

    /// Option is Meta on macOS, so a key pressed with it is not for an input
    /// method.
    fn accepts_text_input(&self, window: &mut Window, _cx: &mut Context<Self>) -> bool {
        Platform::CURRENT != Platform::Mac || !window.modifiers().alt
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Hold {
    /// Releases hold `id` after [`SYNC_TIMEOUT`], unless dropped first.
    fn time(id: HoldId, cx: &mut Context<TerminalSurface>) -> Hold {
        let timeout = cx.spawn(async move |surface, cx| {
            cx.background_executor().timer(SYNC_TIMEOUT).await;
            let _ = surface.update(cx, |surface, _| {
                surface.viewer.release_render_hold(id);
            });
        });
        Hold {
            id,
            _timeout: timeout,
        }
    }
}

impl Blink {
    fn stop(&mut self) {
        self.on = true;
        self.timer = None;
    }

    /// Blinks the cursor at `at`, showing it first whenever it moves.
    fn run(&mut self, at: Option<CursorPosition>, cx: &mut Context<TerminalSurface>) {
        if self.timer.is_some() && self.at == at {
            return;
        }
        self.at = at;
        self.on = true;
        self.timer = Some(cx.spawn(async move |surface, cx| loop {
            cx.background_executor().timer(BLINK_INTERVAL).await;
            let toggled = surface.update(cx, |surface, cx| {
                surface.blink.on = !surface.blink.on;
                cx.notify();
            });
            if toggled.is_err() {
                break;
            }
        }));
    }
}

impl Render for TerminalSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.presented {
            let cell = self.painter.metrics(window).image_cell();
            self.session().set_cell_size(cell);
            if !self.has_cursor {
                let alternate = self
                    .session()
                    .read(|terminal| terminal.input_modes().alternate_screen);
                self.has_cursor = alternate == Some(true);
            }
            let screen = self.viewer.screen();
            let pictures = screen.iter().flat_map(|screen| screen.pictures());
            for picture in self.painter.take_unused_pictures(pictures) {
                cx.drop_image(picture, Some(window));
            }
            let changed = match (&screen, &self.frame) {
                (Some(screen), Some(frame)) => !frame.shows(screen),
                _ => true,
            };
            self.frame = screen.map(|screen| self.painter.prepare(&screen, window));
            if changed {
                self.follow_link(cx);
            }
            self.report_find(cx);
        }
        let has_selection = self.frame.as_ref().is_some_and(Prepared::has_selection);
        if std::mem::replace(&mut self.has_selection, has_selection) != has_selection {
            cx.emit(SurfaceEvent::Selection(has_selection));
        }
        let surface = div()
            .size_full()
            .on_any_mouse_down(cx.listener(Self::mouse_down));
        let Some(frame) = self.frame.clone() else {
            self.blink.stop();
            return surface;
        };

        let cursor = frame.cursor();
        let mark = cursor_mark(&cursor, self.has_keyboard(window)).filter(|_| self.has_cursor);
        if self.presented && mark.is_some_and(|mark| mark.blinks) {
            self.blink.run(cursor.position, cx);
        } else {
            self.blink.stop();
        }
        let mark = mark.filter(|mark| !mark.blinks || self.blink.on);
        let composing = self.composition.text().to_string();
        let (bounds, placement) = (self.bounds.clone(), self.placement.clone());
        let slider = self.fade_scrollbar(window, cx);
        let link = self.link().cloned();
        let pointer = self.cursor_style(window);
        let surface_entity = cx.entity();

        surface.child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |painted, hitbox, window, cx| {
                    bounds.set(painted);
                    placement.set(window.transformation());
                    frame.paint(painted, mark, window, cx);
                    if let Some(link) = &link {
                        frame.paint_link(painted, link, window);
                    }
                    frame.paint_found(painted, window);
                    frame.paint_scrollbar(painted, slider, window);
                    if !composing.is_empty() {
                        frame.paint_preedit(painted, &composing, window, cx);
                    }
                    window.set_cursor_style(pointer, &hitbox);
                    follow_wheel(&surface_entity, hitbox.clone(), window);
                    follow_pointer(surface_entity, hitbox, window);
                },
            )
            .size_full(),
        )
    }
}

#[cfg(test)]
mod tests;
