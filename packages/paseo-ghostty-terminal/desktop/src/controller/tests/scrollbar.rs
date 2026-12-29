//! The scrollbar under the pointer.

use gpui::MouseButton;

use super::pointer::plain;
use super::*;
use crate::scrollbar::HIDE_DELAY;

impl Terminal<'_> {
    fn show_scrollbar(&mut self) {
        let surface = self.node.read_with(self.cx, |node, _| node.surface.clone());
        surface.update(self.cx, |surface, cx| {
            surface.set_scrollbar(true);
            cx.notify();
        });
        self.settle();
    }

    fn offset(&mut self) -> u64 {
        let offset = self.session.read(|terminal| terminal.scrollbar().offset);
        offset.unwrap()
    }
}

#[gpui::test]
fn the_grid_stays_clear_of_the_scrollbar(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    let before = terminal.resizes()[0];

    terminal.show_scrollbar();

    let after = terminal.resizes()[0];
    assert_eq!(after.1, before.1);
    assert!(after.0 < before.0);
}

#[gpui::test]
fn dragging_the_slider_scrolls_and_selects_nothing(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    // All of it in the node.
    terminal.session.resize(40, 10).unwrap();
    terminal.fill_scrollback();
    let bottom = terminal.offset();
    let bar = px(396.);
    let height = terminal
        .node
        .read_with(terminal.cx, |node, cx| node.surface.read(cx).cell().height)
        * 10.;

    // The slider is at the bottom.
    terminal.move_to(point(bar, height - px(5.)), None, plain());
    terminal.down(point(bar, height - px(5.)), MouseButton::Left, 1, plain());
    assert_eq!(terminal.offset(), bottom);
    terminal.move_to(point(px(0.), px(-90.)), Some(MouseButton::Left), plain());
    assert_eq!(terminal.offset(), 0);
    terminal.up(point(px(0.), px(-90.)), MouseButton::Left, plain());
    terminal.move_to(point(px(10.), height), None, plain());
    assert_eq!(terminal.offset(), 0);

    // A press below the slider brings it there.
    terminal.down(point(bar, height - px(1.)), MouseButton::Left, 1, plain());
    assert_eq!(terminal.offset(), bottom);
    assert_eq!(terminal.selected(), None);
}

/// How strong the slider is painted, as part of the text color.
fn strength(terminal: &mut Terminal) -> f32 {
    terminal.settle();
    terminal.cx.executor().advance_clock(HIDE_DELAY);
    terminal.settle();
    let surface = terminal
        .node
        .read_with(terminal.cx, |node, _| node.surface.clone());
    terminal.cx.update(|window, cx| {
        surface.update(cx, |surface, cx| {
            surface.fade_scrollbar(window, cx);
        })
    });
    terminal.cx.executor().advance_clock(HIDE_DELAY);
    terminal
        .cx
        .update(|window, cx| surface.update(cx, |surface, cx| surface.fade_scrollbar(window, cx)))
}

#[gpui::test]
fn a_slider_let_go_of_stays_dark_until_the_pointer_moves(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.session.resize(40, 10).unwrap();
    terminal.fill_scrollback();
    let (bar, outside) = (point(px(396.), px(1.)), point(px(200.), px(20.)));
    terminal.down(bar, MouseButton::Left, 1, plain());

    terminal.move_to(outside, Some(MouseButton::Left), plain());
    assert_eq!(strength(&mut terminal), 0.5);
    terminal.up(outside, MouseButton::Left, plain());
    assert_eq!(strength(&mut terminal), 0.4);
    terminal.move_to(outside + point(px(1.), px(0.)), None, plain());
    assert_eq!(strength(&mut terminal), 0.2);
}

#[gpui::test]
fn with_nothing_to_scroll_a_press_is_the_terminals(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("\x1b[?1000h\x1b[?1006h");

    terminal.down(point(px(398.), px(5.)), MouseButton::Left, 1, plain());

    assert!(terminal.input().starts_with("\x1b[<0;"));
}
