//! What the wheel does to a surface, and its scrollbar: when it shows, and what the
//! pointer does to it.

use gpui::{
    point, px, App, Context, DispatchPhase, Entity, Hitbox, MouseButton, MouseDownEvent, Pixels,
    Point, ScrollEvent, ScrollOffer, Task, Window,
};

use super::TerminalSurface;
use crate::scrollbar::{Fade, Grab, Slider, HIDE_DELAY, WIDTH};

/// How much of the text color the slider is painted with.
const RESTING: f32 = 0.2;
const HOVERED: f32 = 0.4;
const DRAGGED: f32 = 0.5;

#[derive(Default)]
pub(super) struct Scrolling {
    fade: Fade,
    pointer: PointerOver,
    held: Option<Held>,
    /// The first row in view of the frame last drawn.
    offset: Option<u64>,
    /// Runs for a while after the view scrolled.
    lingers: Option<Task<()>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PointerOver {
    terminal: bool,
    scrollbar: bool,
    slider: bool,
}

struct Held {
    grab: Grab,
    /// See [`super::Pressed::unheld_at`].
    unheld_at: Option<Point<Pixels>>,
}

impl Scrolling {
    fn is_wanted(&self) -> bool {
        self.pointer.terminal || self.held.is_some() || self.lingers.is_some()
    }
}

impl TerminalSurface {
    fn slider(&self) -> Option<Slider> {
        self.frame.as_ref()?.slider()
    }

    fn is_on_scrollbar(&self, position: Point<Pixels>) -> bool {
        self.bounds.get().size.width - self.on_grid(position).x <= px(WIDTH)
            && self.slider().is_some()
    }

    /// Follows the pointer, and drags the slider while it is held. `over` says
    /// whether the pointer is over the terminal.
    pub(super) fn point_at_scrollbar(
        &mut self,
        position: Point<Pixels>,
        over: bool,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        let y = f32::from(self.on_grid(position).y);
        let slider = self.slider();
        let scrollbar = over && self.is_on_scrollbar(position);
        let pointer = PointerOver {
            terminal: over,
            scrollbar,
            slider: scrollbar && slider.is_some_and(|slider| slider.span().contains(&y)),
        };
        if std::mem::replace(&mut self.scrolling.pointer, pointer) != pointer {
            cx.notify();
        }
        let Some(held) = &mut self.scrolling.held else {
            return;
        };
        if pressed {
            let grab = held.grab;
            if let Some(slider) = slider {
                self.session().scroll_to(slider.drag(grab, y));
            }
        } else if *held.unheld_at.get_or_insert(position) != position {
            self.release_scrollbar(cx);
        }
    }

    /// Returns whether the press was on the scrollbar.
    pub(super) fn press_scrollbar(
        &mut self,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.button != MouseButton::Left || !self.is_on_scrollbar(event.position) {
            return false;
        }
        let Some(slider) = self.slider() else {
            return false;
        };
        let grab = slider.grab(f32::from(self.on_grid(event.position).y));
        self.scrolling.held = Some(Held {
            grab,
            unheld_at: None,
        });
        self.session().scroll_to(grab.row);
        cx.notify();
        true
    }

    /// Lets go of the slider where the button came up. As in Chrome, the pointer
    /// counts as over what it held until it moves. Returns whether it was held.
    pub(super) fn drop_scrollbar(&mut self, cx: &mut Context<Self>) -> bool {
        let held = self.release_scrollbar(cx);
        if held {
            self.scrolling.pointer = PointerOver {
                terminal: true,
                scrollbar: true,
                slider: true,
            };
        }
        held
    }

    /// Returns whether the slider was held.
    fn release_scrollbar(&mut self, cx: &mut Context<Self>) -> bool {
        let held = self.scrolling.held.take().is_some();
        if held {
            cx.notify();
        }
        held
    }

    pub(super) fn holds_scrollbar(&self) -> bool {
        self.scrolling.held.is_some()
    }

    /// Whether the pointer does something to the scrollbar.
    pub(super) fn uses_scrollbar(&self) -> bool {
        self.holds_scrollbar() || self.scrolling.pointer.scrollbar
    }

    /// Shows or hides the scrollbar for the frame about to be painted. Returns
    /// how much of the text color to paint the slider with.
    pub(crate) fn fade_scrollbar(&mut self, window: &Window, cx: &mut Context<Self>) -> f32 {
        let offset = self.frame.as_ref().and_then(|frame| frame.offset());
        let before = std::mem::replace(&mut self.scrolling.offset, offset);
        if before.is_some() && before != offset {
            self.scrolling.lingers = Some(cx.spawn(async move |surface, cx| {
                cx.background_executor().timer(HIDE_DELAY).await;
                let _ = surface.update(cx, |surface, cx| {
                    surface.scrolling.lingers = None;
                    cx.notify();
                });
            }));
        }
        let now = cx.background_executor().now();
        let scrolling = &mut self.scrolling;
        scrolling.fade.set(scrolling.is_wanted(), now);
        if scrolling.fade.is_changing(now) {
            window.request_animation_frame();
        }
        let strength = if scrolling.held.is_some() {
            DRAGGED
        } else if scrolling.pointer.slider {
            HOVERED
        } else {
            RESTING
        };
        strength * scrolling.fade.opacity(now)
    }
}

/// Hears the wheel. Called while painting, for one frame.
///
/// The terminal has a use for every event over it, for the program in it or for the
/// history, so nothing around it scrolls with it. A gesture that began beside it
/// stays with what it scrolls there.
pub(super) fn follow_wheel(surface: &Entity<TerminalSurface>, hitbox: Hitbox, window: &mut Window) {
    let surface = surface.downgrade();
    let key = surface.entity_id().as_u64() as usize;
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx: &mut App| {
        if phase == DispatchPhase::Capture {
            let offer = ScrollOffer {
                key,
                under_pointer: hitbox.should_handle_scroll(window),
                scrolls: point(true, true),
                offset: Point::default(),
                max: Point::default(),
                prevents_default: true,
            };
            window.offer_scroll(event, offer);
        } else if window.take_scroll(event, key).is_some() {
            let _ = surface.update(cx, |surface, cx| surface.wheel(event, cx));
        }
    });
}
