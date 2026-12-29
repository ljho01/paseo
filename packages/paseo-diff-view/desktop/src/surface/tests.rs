use gpui::{
    div, point, AppContext, InteractiveElement, IntoElement, Modifiers, ParentElement, Render,
    ScrollDelta, StatefulInteractiveElement, Styled, TestAppContext, TouchPhase, VisualTestContext,
};
use serde_json::json;

use super::*;

/// The scroll view the app shows a document in, with room to scroll down.
struct Page(gpui::Entity<DiffSurface>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let document = div().h(px(5000.)).child(self.0.clone());
        div()
            .id("page")
            .size_full()
            .overflow_y_scroll()
            .child(document)
    }
}

/// A document 300 wide with the code of two files, 500 wide, from 30 to 100 and from
/// 130 to 200 down.
fn show(cx: &mut TestAppContext) -> (gpui::Entity<DiffSurface>, &mut VisualTestContext) {
    let file = |top: f32| {
        json!({
            "path": format!("{top}.ts"), "name": "a.ts", "directory": "", "additions": "+1",
            "deletions": "-1", "change": "modified", "top": top, "bottom": top + 100.,
            "headerHeight": 30, "collapsed": false, "gutterWidth": 30, "contentWidth": 500,
            "offset": 0,
        })
    };
    let typeface = json!({ "family": "", "size": 13, "statSize": 12 });
    let colors = json!({
        "surface": 0, "headerSurface": 0, "headerActiveSurface": 0, "headerBorder": 0,
        "border": 0, "foreground": 0, "foregroundMuted": 0, "added": 0, "deleted": 0,
        "modified": 0, "selection": 0,
    });
    let drawing: Drawing = serde_json::from_value(json!({
        "width": 300, "lineHeight": 20, "code": typeface, "header": typeface, "colors": colors,
        "files": [file(0.), file(100.)], "rows": [],
    }))
    .unwrap();
    let (page, cx) = cx.add_window_view(|_, cx| {
        Page(cx.new(|cx| {
            let mut surface = DiffSurface::default();
            surface.set_drawing(drawing, cx);
            surface
        }))
    });
    let surface = page.read_with(cx, |page, _| page.0.clone());
    cx.run_until_parked();
    (surface, cx)
}

fn offsets(surface: &gpui::Entity<DiffSurface>, cx: &VisualTestContext) -> [f32; 2] {
    surface.read_with(cx, |surface, _| {
        ["0.ts", "100.ts"].map(|path| surface.offsets[path])
    })
}

fn send(cx: &mut VisualTestContext, y: f32, delta: ScrollDelta, touch_phase: TouchPhase) {
    cx.simulate_event(ScrollEvent {
        position: point(px(50.), px(y)),
        delta,
        touch_phase,
        ..ScrollEvent::default()
    });
}

fn swipe(cx: &mut VisualTestContext, y: f32, deltas: &[(f32, f32)]) {
    send(cx, y, ScrollDelta::default(), TouchPhase::Started);
    for &(x, y_delta) in deltas {
        let delta = ScrollDelta::Pixels(point(px(x), px(y_delta)));
        send(cx, y, delta, TouchPhase::Moved);
    }
    send(cx, y, ScrollDelta::default(), TouchPhase::Ended);
}

#[gpui::test]
fn a_gesture_keeps_what_it_began_with(cx: &mut TestAppContext) {
    let (surface, cx) = show(cx);

    swipe(cx, 50., &[(-10., -2.), (-10., -1.)]);
    assert_eq!(offsets(&surface, cx), [20., 0.]);

    // Up and down is not for the code, and neither is what follows it.
    swipe(cx, 50., &[(0., -10.), (-10., 0.)]);
    assert_eq!(offsets(&surface, cx), [20., 0.]);
}

#[gpui::test]
fn the_code_under_the_pointer_scrolls_to_its_end(cx: &mut TestAppContext) {
    let (surface, cx) = show(cx);

    swipe(cx, 110., &[(-10., 0.)]);
    assert_eq!(offsets(&surface, cx), [0., 0.], "over the header");

    swipe(cx, 150., &[(-150., 0.), (-150., 0.)]);
    assert_eq!(offsets(&surface, cx), [0., 200.]);
}

#[gpui::test]
fn shift_turns_a_wheel_sideways(cx: &mut TestAppContext) {
    let (surface, cx) = show(cx);
    let tick = |cx: &mut VisualTestContext, modifiers| {
        cx.simulate_event(ScrollEvent {
            position: point(px(50.), px(50.)),
            delta: ScrollDelta::Lines(point(0., -1.)),
            modifiers,
            ..ScrollEvent::default()
        });
    };

    tick(cx, Modifiers::shift());
    assert_eq!(offsets(&surface, cx), [40., 0.]);
}
