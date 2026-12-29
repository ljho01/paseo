//! Links under the pointer: asking JS for them, and what a click opens.

use gpui::{CursorStyle, MouseButton};

use super::pointer::{at, plain};
use super::*;

impl Terminal<'_> {
    fn links(&mut self, line: i32, starts: &[i32], ends: &[i32]) {
        let surface = self.node.read_with(self.cx, |node, _| node.surface.clone());
        surface.update(self.cx, |surface, cx| {
            surface.set_links(line, starts, ends, cx)
        });
        self.settle();
    }

    /// Until JS can be asked about links again.
    fn rest(&mut self) {
        self.cx.executor().advance_clock(LINK_INTERVAL);
        self.settle();
    }

    fn cursor(&mut self) -> CursorStyle {
        let node = self.node.clone();
        self.cx
            .update(|window, cx| node.read(cx).surface.read(cx).cursor_style(window))
    }
}

fn asked(line: i32, text: &str) -> Output {
    Output::FindLinks {
        line,
        text: text.to_string(),
    }
}

fn opened(target: LinkTarget, aside: bool) -> Output {
    Output::OpenLink { target, aside }
}

#[gpui::test]
fn a_link_that_js_found_opens_on_a_click(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("see src/a.rs:3\r\nnothing");
    let (word, link) = (at(&mut terminal, 1, 0), at(&mut terminal, 6, 0));
    let below = at(&mut terminal, 1, 1);

    terminal.move_to(word, None, plain());
    assert_eq!(terminal.events(), [asked(1, "see src/a.rs:3")]);
    terminal.links(1, &[4], &[14]);
    terminal.move_to(link, None, plain());
    assert_eq!(terminal.events(), []);

    let found = LinkTarget::Found { line: 1, index: 0 };
    terminal.click(link, 1, plain());
    assert_eq!(terminal.events(), [opened(found.clone(), false)]);
    terminal.click(link, 1, Modifiers::command());
    assert_eq!(terminal.events(), [opened(found, true)]);

    // A press elsewhere, or a release elsewhere, opens nothing.
    terminal.click(word, 1, plain());
    terminal.down(link, MouseButton::Left, 1, plain());
    terminal.move_to(word, Some(MouseButton::Left), plain());
    terminal.up(word, MouseButton::Left, plain());
    assert_eq!(terminal.events(), []);

    terminal.rest();
    terminal.move_to(below, None, plain());
    assert_eq!(terminal.events(), [asked(2, "nothing")]);
}

#[gpui::test]
fn js_is_asked_about_a_line_once_it_stands_still(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("one");
    let line = at(&mut terminal, 1, 0);
    terminal.move_to(line, None, plain());
    assert_eq!(terminal.events(), [asked(1, "one")]);

    for (column, text) in ["two", "three", "four"].into_iter().enumerate() {
        terminal.program(&format!("\x1b[H\x1b[2K{text}"));
        let across = at(&mut terminal, column as u16 + 2, 0);
        terminal.move_to(across, None, plain());
    }
    // It has changed since the pointer moved last.
    terminal.program("\x1b[H\x1b[2Kfive");
    terminal.rest();
    assert_eq!(terminal.events(), []);
    terminal.rest();
    assert_eq!(terminal.events(), [asked(5, "five")]);

    terminal.rest();
    assert_eq!(terminal.events(), []);
}

#[gpui::test]
fn a_hyperlink_opens_its_address_past_a_program_that_tracks_the_mouse(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("\x1b[?1000h\x1b[?1006h\x1b]8;;https://a.test\x1b\\text\x1b]8;;\x1b\\");
    let link = at(&mut terminal, 2, 0);
    terminal.move_to(link, None, plain());
    terminal.events();

    terminal.click(link, 1, plain());

    assert_eq!(terminal.input(), "\x1b[<0;3;1M\x1b[<0;3;1m");
    let target = LinkTarget::Uri("https://a.test".to_string());
    assert_eq!(terminal.events(), [opened(target, false)]);
}

#[gpui::test]
fn a_link_is_looked_for_again_when_its_line_changes(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("a.rs");
    let link = at(&mut terminal, 1, 0);
    terminal.move_to(link, None, plain());
    terminal.links(1, &[0], &[4]);
    terminal.events();
    terminal.rest();

    terminal.program(":1");
    assert_eq!(terminal.events(), [asked(2, "a.rs:1")]);
    // There is no link to keep up to date until the answer comes.
    terminal.rest();
    terminal.program("2");
    assert_eq!(terminal.events(), []);
}

#[gpui::test]
fn the_pointer_shows_what_a_click_would_do(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("a.rs text");
    let (link, text) = (at(&mut terminal, 1, 0), at(&mut terminal, 6, 0));
    terminal.move_to(link, None, plain());
    assert_eq!(terminal.cursor(), CursorStyle::IBeam);
    terminal.links(1, &[0], &[4]);
    assert_eq!(terminal.cursor(), CursorStyle::PointingHand);

    terminal.move_to(text, None, plain());
    assert_eq!(terminal.cursor(), CursorStyle::IBeam);
    terminal.cx.simulate_modifiers_change(Modifiers::alt());
    assert_eq!(terminal.cursor(), CursorStyle::Crosshair);
    terminal.cx.simulate_modifiers_change(plain());

    terminal.program("\x1b[?1000h");
    assert_eq!(terminal.cursor(), CursorStyle::Arrow);
}

#[gpui::test]
fn a_right_press_selects_the_link_it_is_on(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("open (a b.rs) now");
    let link = at(&mut terminal, 8, 0);
    terminal.move_to(link, None, plain());
    terminal.links(1, &[6], &[12]);

    terminal.down(link, MouseButton::Right, 1, plain());

    assert_eq!(terminal.selected().as_deref(), Some("a b.rs"));
}
