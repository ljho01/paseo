//! What the pointer is over: a link, the text or a program that tracks the
//! mouse. It decides the cursor's shape and what a click opens.

use gpui::{
    App, Context, CursorStyle, DispatchPhase, Entity, Hitbox, ModifiersChangedEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window,
};

use super::{SurfaceEvent, TerminalSurface, LINK_INTERVAL};
use crate::links::{Link, LinkTarget};

impl TerminalSurface {
    pub(super) fn zoom(&self) -> f32 {
        self.placement.get().rotation_scale[0][0]
    }

    /// A window position, from the top left of the grid.
    pub(super) fn on_grid(&self, position: Point<Pixels>) -> Point<Pixels> {
        let inverse = self.placement.get().inverse();
        let position = inverse.map_or(position, |matrix| matrix.transform_logical_point(position));
        position - self.bounds.get().origin
    }

    /// The viewport row and column at a window position.
    fn cell_at(&self, position: Point<Pixels>) -> Option<(u16, u16)> {
        let frame = self.frame.as_ref()?;
        let (cell, at) = (frame.metrics(), self.on_grid(position));
        let row = at.y / cell.line_height;
        let column = at.x / cell.cell_width;
        let (cols, rows) = frame.grid();
        (row >= 0. && column >= 0. && row < f32::from(rows) && column < f32::from(cols))
            .then_some((row as u16, column as u16))
    }

    /// Looks for a link where the pointer now is.
    pub(super) fn point_at(&mut self, position: Point<Pixels>, over: bool, cx: &mut Context<Self>) {
        let at = self.cell_at(position).filter(|_| over);
        if at == self.hover.at() {
            return;
        }
        let before = self.link().cloned();
        match at {
            Some(at) => self.read_line(at, cx),
            None => self.hover.leave(),
        }
        if self.link() != before.as_ref() {
            cx.notify();
        }
    }

    /// Looks again after the screen changed under a pointer that is on a link.
    pub(super) fn follow_link(&mut self, cx: &mut Context<Self>) {
        if let (Some(_), Some(at)) = (self.link(), self.hover.at()) {
            self.read_line(at, cx);
        }
    }

    fn read_line(&mut self, at: (u16, u16), cx: &mut Context<Self>) {
        let line = self.session().line(at.0).unwrap_or_default();
        self.hover.follow(at, line);
        self.ask_for_links(cx);
    }

    /// Asks JS about the line under the pointer, unless there has just been a
    /// question.
    fn ask_for_links(&mut self, cx: &mut Context<Self>) {
        if self.link_pause.is_some() {
            return;
        }
        let Some((line, text)) = self.hover.question() else {
            return;
        };
        let text = text.to_string();
        cx.emit(SurfaceEvent::FindLinks { line, text });
        self.pause_links(cx);
    }

    /// Asks nothing more until the line under the pointer has stood still for
    /// [`LINK_INTERVAL`]. Output that streams past would raise a question a frame,
    /// each about a line that is gone by the time of the answer.
    fn pause_links(&mut self, cx: &mut Context<Self>) {
        let texts = self.hover.texts();
        self.link_pause = Some(cx.spawn(async move |surface, cx| {
            cx.background_executor().timer(LINK_INTERVAL).await;
            let _ = surface.update(cx, |surface, cx| {
                let Some(at) = surface.hover.at() else {
                    surface.link_pause = None;
                    return;
                };
                let before = surface.link().cloned();
                surface.read_line(at, cx);
                if surface.hover.texts() != texts {
                    surface.pause_links(cx);
                } else {
                    surface.link_pause = None;
                    surface.ask_for_links(cx);
                }
                if surface.link() != before.as_ref() {
                    cx.notify();
                }
            });
        }));
    }

    /// Takes the links JS found in the text of [`SurfaceEvent::FindLinks`].
    pub fn set_links(&mut self, line: i32, starts: &[i32], ends: &[i32], cx: &mut Context<Self>) {
        self.hover.answer(line, starts, ends);
        cx.notify();
    }

    /// The link under the pointer.
    pub(super) fn link(&self) -> Option<&Link> {
        self.hover.link()
    }

    pub(super) fn link_target(&self) -> Option<LinkTarget> {
        self.link().map(|link| link.target.clone())
    }

    /// The pointer's shape over the terminal.
    pub fn cursor_style(&self, window: &Window) -> CursorStyle {
        let tracking = self
            .frame
            .as_ref()
            .is_some_and(|frame| frame.mouse_tracking());
        if self.uses_scrollbar() {
            CursorStyle::Arrow
        } else if window.modifiers().alt && self.has_keyboard(window) {
            // Option and a drag select a block.
            CursorStyle::Crosshair
        } else if self.link().is_some() {
            CursorStyle::PointingHand
        } else if tracking {
            CursorStyle::Arrow
        } else {
            CursorStyle::IBeam
        }
    }
}

/// Follows a drag and its release wherever the pointer goes in the window, and
/// the pointer's motion while it is over the grid. Called while painting, for
/// one frame.
pub(super) fn follow_pointer(
    surface: Entity<TerminalSurface>,
    hitbox: Hitbox,
    window: &mut Window,
) {
    let moved = surface.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx: &mut App| {
        if phase == DispatchPhase::Capture {
            let over = hitbox.is_hovered(window);
            moved.update(cx, |surface, cx| {
                surface.mouse_moved(event, over, cx);
            });
        }
    });
    let left = surface.clone();
    window.on_mouse_event(move |event: &MouseExitEvent, phase, _, cx: &mut App| {
        if phase == DispatchPhase::Capture {
            left.update(cx, |surface, cx| {
                surface.point_at(event.position, false, cx);
                let pressed = event.pressed_button.is_some();
                surface.point_at_scrollbar(event.position, false, pressed, cx);
            });
        }
    });
    let pressed = surface.downgrade();
    window.on_modifiers_changed(move |_: &ModifiersChangedEvent, _, cx| {
        // The cursor's shape depends on them.
        let _ = pressed.update(cx, |_, cx| cx.notify());
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx: &mut App| {
        if phase == DispatchPhase::Capture {
            surface.update(cx, |surface, cx| surface.mouse_up(event, cx));
        }
    });
}
