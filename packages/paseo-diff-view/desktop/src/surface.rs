//! The GPUI view of one drawing: its sideways scrolling, and the presses it
//! tells JS about.

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use gpui::{
    canvas, div, point, px, Bounds, Context, DispatchPhase, EntityId, EventEmitter, HitboxBehavior,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point,
    Render, ScrollEvent, ScrollOffer, Styled, TransformationMatrix, Window,
};

use crate::drawing::Drawing;
use crate::painter::{Fonts, Highlight, Scene};

/// What one line of a mouse wheel scrolls.
const WHEEL_LINE: Pixels = px(40.);

#[derive(Clone, Debug, PartialEq)]
pub enum SurfaceEvent {
    Press {
        /// In the document.
        at: Point<Pixels>,
        /// As `MouseEvent.button` has it.
        button: i32,
        click_count: usize,
        control: bool,
    },
    Scroll {
        path: String,
        offset: f32,
    },
}

#[derive(Default)]
pub struct DiffSurface {
    drawing: Drawing,
    fonts: Option<Fonts>,
    offsets: HashMap<String, f32>,
    selection: Vec<Highlight>,
    active_file: Option<usize>,
    /// Where the document was last painted.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// What places `bounds` on the window: its zoom.
    placement: Cell<TransformationMatrix>,
}

impl EventEmitter<SurfaceEvent> for DiffSurface {}

impl DiffSurface {
    pub fn set_drawing(&mut self, mut drawing: Drawing, cx: &mut Context<Self>) {
        self.offsets = drawing
            .files
            .iter()
            .map(|file| {
                let offset = self.offsets.get(&file.path).unwrap_or(&file.offset);
                let offset = offset.clamp(0., file.overflow(drawing.width));
                (file.path.clone(), offset)
            })
            .collect();
        drawing.reuse_shapes(std::mem::take(&mut self.drawing));
        self.drawing = drawing;
        self.fonts = None;
        cx.notify();
    }

    pub fn set_marks(
        &mut self,
        selection: Vec<Highlight>,
        active_file: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if self.selection != selection || self.active_file != active_file {
            self.selection = selection;
            self.active_file = active_file;
            cx.notify();
        }
    }

    fn document_point(&self, position: Point<Pixels>, window: &Window) -> Point<Pixels> {
        let position = window.to_local(&self.placement.get(), position);
        position.unwrap_or_default() - self.bounds.get().origin
    }

    fn pressed(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            MouseButton::Navigate(_) => return,
        };
        cx.emit(SurfaceEvent::Press {
            at: self.document_point(event.position, window),
            button,
            click_count: event.click_count,
            control: event.modifiers.control,
        });
    }

    /// Scrolls the code of a file sideways. The code of each is one of the window's
    /// scroll containers, as the scroll view around the document is, and the window
    /// gives a gesture to one of them.
    fn scrolled(
        &mut self,
        event: &ScrollEvent,
        phase: DispatchPhase,
        over: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The code follows the fingers on screen, whatever the window's zoom.
        let zoom = self.placement.get().rotation_scale[0][0];
        let y = f32::from(self.document_point(event.position, window).y);
        for (index, file) in self.drawing.files.iter().enumerate() {
            let overflow = file.overflow(self.drawing.width);
            if file.collapsed || overflow <= 0. {
                continue;
            }
            let Some(offset) = self.offsets.get_mut(&file.path) else {
                continue;
            };
            let key = container(cx.entity_id(), index);
            if phase == DispatchPhase::Capture {
                let code = file.top + file.header_height..file.bottom;
                window.offer_scroll(
                    event,
                    ScrollOffer {
                        key,
                        under_pointer: over && code.contains(&y),
                        scrolls: point(true, false),
                        offset: point(px(-*offset * zoom), px(0.)),
                        max: point(px(overflow * zoom), px(0.)),
                        prevents_default: false,
                    },
                );
                continue;
            }
            let Some(taken) = window.take_scroll(event, key) else {
                continue;
            };
            let delta = f32::from(taken.delta.pixel_delta(WHEEL_LINE).x) / zoom;
            let next = (*offset - delta).clamp(0., overflow);
            if next != *offset {
                *offset = next;
                cx.emit(SurfaceEvent::Scroll {
                    path: file.path.clone(),
                    offset: next,
                });
                cx.notify();
            }
            return;
        }
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut gpui::App) {
        self.bounds.set(bounds);
        self.placement.set(window.transformation());
        if self.drawing.width <= 0. {
            return;
        }
        let fonts = self
            .fonts
            .get_or_insert_with(|| Fonts::of(&self.drawing, window.text_system()));
        let scene = Scene {
            drawing: &self.drawing,
            fonts,
            offsets: &self.offsets,
            selection: &self.selection,
            active_file: self.active_file,
        };
        scene.paint(bounds, window, cx);
    }
}

impl Render for DiffSurface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = cx.entity();
        div()
            .size_full()
            .on_any_mouse_down(cx.listener(Self::pressed))
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, cx| {
                        let scrolled = surface.downgrade();
                        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                            let over = hitbox.should_handle_scroll(window);
                            let _ = scrolled.update(cx, |surface, cx| {
                                surface.scrolled(event, phase, over, window, cx);
                            });
                        });
                        surface.update(cx, |surface, cx| surface.paint(bounds, window, cx));
                    },
                )
                .size_full(),
            )
    }
}

/// The identity of the code of the file at `index` among the window's scroll containers.
fn container(surface: EntityId, index: usize) -> usize {
    let mut hasher = DefaultHasher::new();
    (surface, index).hash(&mut hasher);
    hasher.finish() as usize
}

#[cfg(test)]
mod tests;
