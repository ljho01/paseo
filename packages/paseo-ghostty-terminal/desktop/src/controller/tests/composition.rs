//! Text an input method is composing, and what sends it.

use gpui::{Bounds, EntityInputHandler, MouseButton, MouseDownEvent};

use super::*;

impl Terminal<'_> {
    /// Each of `steps` is what the input method has composed so far.
    fn compose(&mut self, steps: &[&str]) {
        for step in steps {
            self.cx
                .update(|window, cx| assert!(window.simulate_marked_text(step, cx)));
            self.settle();
        }
    }

    fn commit(&mut self, text: &str) {
        self.cx
            .update(|window, cx| assert!(window.simulate_committed_text(text, cx)));
        self.settle();
    }

    fn surface(&mut self) -> Entity<TerminalSurface> {
        self.node.read_with(self.cx, |node, _| node.surface.clone())
    }

    fn composing(&mut self) -> bool {
        self.surface().update_in(self.cx, |surface, window, cx| {
            surface.marked_text_range(window, cx).is_some()
        })
    }

    /// Where the input method puts its candidates.
    fn candidates(&mut self) -> Bounds<Pixels> {
        self.surface().update_in(self.cx, |surface, window, cx| {
            surface
                .bounds_for_range(0..1, Bounds::default(), window, cx)
                .unwrap()
        })
    }
}

#[gpui::test]
fn composed_text_is_sent_once_it_is_committed(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);

    terminal.compose(&["ㅎ", "하", "한"]);
    assert!(terminal.composing());
    assert_eq!(terminal.input(), "");

    // The next syllable starts as this one is committed.
    terminal.commit("한");
    terminal.compose(&["ㄱ", "그", "글"]);
    assert_eq!(terminal.input(), "한");
    terminal.commit("글");
    assert_eq!(terminal.input(), "글");
    assert!(!terminal.composing());
}

#[gpui::test]
fn composition_that_is_deleted_sends_nothing(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);

    terminal.compose(&["ㅎ", ""]);

    assert!(!terminal.composing());
    assert_eq!(terminal.press("enter"), "\r");
}

#[gpui::test]
fn a_pending_syllable_goes_before_the_key_that_follows(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);

    for (key, bytes) in [
        ("enter", "\r"),
        ("tab", "\t"),
        ("escape", "\x1b"),
        ("backspace", "\x7f"),
        ("left", "\x1b[D"),
        ("ctrl-c", "\x03"),
        ("x", "x"),
    ] {
        terminal.compose(&["한"]);
        assert_eq!(terminal.press(key), format!("한{bytes}"), "{key}");
        assert!(!terminal.composing());
    }
}

#[gpui::test]
fn a_pending_syllable_goes_before_a_paste(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.clipboard("pasted");

    terminal.compose(&["한"]);
    assert_eq!(terminal.press("ctrl-v"), "한pasted");

    terminal.compose(&["한"]);
    terminal.edit(EditCommand::Paste);
    assert_eq!(terminal.input(), "한pasted");
}

#[gpui::test]
fn a_click_sends_a_pending_syllable(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("\x1b[?1000h\x1b[?1006h");
    terminal.compose(&["한"]);

    terminal.cx.simulate_event(MouseDownEvent {
        position: point(px(1.), px(1.)),
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    terminal.settle();

    assert_eq!(terminal.input(), "한\x1b[<0;1;1M");
}

#[gpui::test]
fn losing_focus_sends_a_pending_syllable(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("\x1b[?1004h");
    let controller = terminal.controller.clone();
    terminal.compose(&["한"]);

    terminal.cx.update(|window, cx| controller.blur(window, cx));
    terminal.settle();

    assert_eq!(terminal.input(), "한\x1b[O");
}

#[gpui::test]
fn hiding_the_view_sends_a_pending_syllable(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    let surface = terminal.surface();
    terminal.compose(&["한"]);

    surface.update(terminal.cx, |surface, cx| surface.set_presented(false, cx));
    terminal.settle();

    assert_eq!(terminal.input(), "한");
}

#[gpui::test]
fn candidates_appear_at_the_cursor(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    let cell = terminal
        .surface()
        .read_with(terminal.cx, |surface, _| surface.cell());

    terminal.program("\x1b[3;5H");
    terminal.compose(&["한"]);

    let at = terminal.candidates();
    assert!((at.origin.x - cell.width * 4.).abs() <= px(1.), "{at:?}");
    assert!((at.origin.y - cell.height * 2.).abs() <= px(1.), "{at:?}");
    assert!(at.size.width > px(1.));
}

#[gpui::test]
fn composing_returns_to_the_cursor(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.fill_scrollback();
    let bottom = terminal.top_line();
    terminal.scroll(lines(3.), Modifiers::default());

    terminal.compose(&["ㅎ"]);

    assert_eq!(terminal.top_line(), bottom);
}
