use std::cell::RefCell;

use gpui::{
    AnyElement, AppContext, AvailableSpace, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    ScrollDelta, TestAppContext, TouchPhase, VisualTestContext,
};

use super::*;
use crate::document::{Config, Update};
use crate::text::set_text_system;

/// Draws its child `zoom` times as large, as a zoomed window does.
struct Zoomed {
    zoom: f32,
    child: AnyElement,
}

impl IntoElement for Zoomed {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Zoomed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let fill = gpui::relative(1.).into();
        let style = gpui::Style {
            size: gpui::size(fill, fill),
            ..gpui::Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_zoom(self.zoom, |window| {
            let space = gpui::size(px(200.), px(100.)).map(AvailableSpace::Definite);
            self.child
                .prepaint_as_root(Point::default(), space, window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_zoom(self.zoom, |window| self.child.paint(window, cx));
    }
}

struct Page {
    editor: Entity<EditorSurface>,
    zoom: f32,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Zoomed {
            zoom: self.zoom,
            child: self.editor.clone().into_any_element(),
        }
    }
}

type Events = Rc<RefCell<Vec<Event>>>;

/// Editor `id` with a hundred lines on 200 by 100 pixels, and what it tells JS.
fn show(id: i32, zoom: f32, cx: &mut TestAppContext) -> (Arc<Shared>, Events, &mut VisualTestContext) {
    set_text_system(cx.text_system().clone());
    let mut document = Document::open(&"a line that is wider than the editor\n".repeat(100));
    document.update(Update {
        config: Some(Config {
            font_family: "monospace".to_string(),
            font_size: 12.,
            line_height: 20.,
            ..Config::default()
        }),
        ..Update::default()
    });
    let id = (rn_gpui_module::HostId::FIRST, id);
    registry::open(id, document);
    let shared = registry::attach(id);
    let events = Events::default();
    let (_, cx) = cx.add_window_view({
        let (shared, events) = (shared.clone(), events.clone());
        move |_, cx| Page {
            zoom,
            editor: cx.new(|cx| {
                let emit: Emit = Rc::new(move |event| events.borrow_mut().push(event));
                EditorSurface::new(id, shared, emit, Rc::default(), cx)
            }),
        }
    });
    cx.run_until_parked();
    (shared, events, cx)
}

fn scroll(shared: &Shared) -> (f64, f32) {
    shared.with(|document| document.scroll()).unwrap()
}

fn swipe(deltas: &[(f32, f32)], cx: &mut VisualTestContext) {
    let moves = deltas.iter().map(|&delta| (TouchPhase::Moved, delta));
    let ends = |phase| std::iter::once((phase, (0., 0.)));
    for (touch_phase, (x, y)) in ends(TouchPhase::Started).chain(moves).chain(ends(TouchPhase::Ended))
    {
        cx.simulate_event(ScrollEvent {
            position: point(px(50.), px(50.)),
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            touch_phase,
            ..ScrollEvent::default()
        });
    }
}

#[gpui::test]
fn a_gesture_goes_the_way_it_began(cx: &mut TestAppContext) {
    let (shared, _, cx) = show(-1, 1., cx);
    swipe(&[(-1., -20.), (-3., -20.)], cx);
    assert_eq!(scroll(&shared), (40., 0.));
    swipe(&[(-20., -1.), (-20., -3.)], cx);
    assert_eq!(scroll(&shared), (40., 40.));
}

#[gpui::test]
fn a_zoomed_editor_follows_the_fingers_and_the_pointer(cx: &mut TestAppContext) {
    let (shared, events, cx) = show(-2, 2., cx);
    swipe(&[(0., -40.)], cx);
    assert_eq!(scroll(&shared), (20., 0.));

    cx.simulate_mouse_down(point(px(100.), px(60.)), MouseButton::Left, Modifiers::default());
    let pressed = events.borrow().iter().find_map(|event| match event {
        Event::Mouse { x, y, .. } => Some((*x, *y)),
        _ => None,
    });
    assert_eq!(pressed, Some((50., 30.)));
}
