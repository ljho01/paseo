//! The pointer over a mounted terminal: selecting, and telling a program that
//! tracks the mouse.

use std::time::Duration;

use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Point};

use super::*;
use crate::surface::AUTOSCROLL_INTERVAL;

/// Where in cell `column` of row `row`, `across` of the way from its left.
pub(super) fn within(terminal: &mut Terminal, column: f32, across: f32, row: f32) -> Point<Pixels> {
    let cell = terminal
        .node
        .read_with(terminal.cx, |node, cx| node.surface.read(cx).cell());
    point(cell.width * (column + across), cell.height * (row + 0.5))
}

/// In the left half of a cell.
pub(super) fn at(terminal: &mut Terminal, column: u16, row: u16) -> Point<Pixels> {
    within(terminal, column.into(), 0.4, row.into())
}

/// In the right half of a cell, where a drag takes the cell in.
pub(super) fn past(terminal: &mut Terminal, column: u16, row: u16) -> Point<Pixels> {
    within(terminal, column.into(), 0.6, row.into())
}

impl Terminal<'_> {
    pub(super) fn down(
        &mut self,
        position: Point<Pixels>,
        button: MouseButton,
        clicks: usize,
        held: Modifiers,
    ) {
        self.cx.simulate_event(MouseDownEvent {
            position,
            button,
            modifiers: held,
            click_count: clicks,
            first_mouse: false,
        });
        self.settle();
    }

    pub(super) fn move_to(
        &mut self,
        position: Point<Pixels>,
        pressed: Option<MouseButton>,
        held: Modifiers,
    ) {
        self.cx.simulate_event(MouseMoveEvent {
            position,
            pressed_button: pressed,
            modifiers: held,
        });
        self.settle();
    }

    pub(super) fn up(&mut self, position: Point<Pixels>, button: MouseButton, held: Modifiers) {
        self.cx.simulate_event(MouseUpEvent {
            position,
            button,
            modifiers: held,
            click_count: 1,
        });
        self.settle();
    }

    pub(super) fn click(&mut self, position: Point<Pixels>, clicks: usize, held: Modifiers) {
        self.down(position, MouseButton::Left, clicks, held);
        self.up(position, MouseButton::Left, held);
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>, held: Modifiers) {
        self.down(from, MouseButton::Left, 1, held);
        self.move_to(to, Some(MouseButton::Left), held);
        self.up(to, MouseButton::Left, held);
    }

    pub(super) fn selected(&mut self) -> Option<String> {
        self.session.selected_text()
    }

    /// The selection changes told to JS since this was last asked.
    fn selections(&mut self) -> Vec<bool> {
        let mut changes = Vec::new();
        self.outputs.borrow_mut().retain(|output| match output {
            Output::Selection(selected) => {
                changes.push(*selected);
                false
            }
            _ => true,
        });
        changes
    }
}

pub(super) fn plain() -> Modifiers {
    Modifiers::default()
}

#[gpui::test]
fn dragging_selects_and_control_c_copies_until_something_is_typed(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("hello world");
    let (from, to) = (at(&mut terminal, 0, 0), past(&mut terminal, 4, 0));

    terminal.drag(from, to, plain());

    assert_eq!(terminal.selected().as_deref(), Some("hello"));
    assert_eq!(terminal.selections(), [true]);
    assert_eq!(terminal.press("ctrl-c"), "");
    assert_eq!(terminal.copy().as_deref(), Some("hello"));

    assert_eq!(terminal.press("x"), "x");
    assert_eq!(terminal.selections(), [false]);
    assert_eq!(terminal.press("ctrl-c"), "\x03");
}

#[gpui::test]
fn clicks_select_words_and_lines_shift_extends_and_a_click_clears(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("hello world\r\n漢字 👨\u{200d}👩\u{200d}👧 ok");
    let word = at(&mut terminal, 8, 0);

    terminal.click(word, 2, plain());
    assert_eq!(terminal.selected().as_deref(), Some("world"));

    terminal.click(word, 3, plain());
    assert_eq!(terminal.selected().as_deref(), Some("hello world"));

    terminal.click(word, 1, plain());
    assert_eq!(terminal.selected(), None);
    assert_eq!(terminal.selections(), [true, false]);

    let end = past(&mut terminal, 9, 1);
    terminal.click(end, 1, Modifiers::shift());
    assert_eq!(
        terminal.selected().as_deref(),
        Some("rld\n漢字 👨\u{200d}👩\u{200d}👧 ok")
    );
    assert_eq!(terminal.press("ctrl-shift-c"), "");
    assert_eq!(terminal.copy(), terminal.selected());
}

#[gpui::test]
fn a_drag_past_the_top_scrolls_back_and_keeps_selecting(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.fill_scrollback();
    let top = terminal.top_line();
    let from = past(&mut terminal, 6, 1);

    terminal.down(from, MouseButton::Left, 1, plain());
    terminal.move_to(point(px(0.), px(-20.)), Some(MouseButton::Left), plain());
    for _ in 0..3 {
        terminal.cx.executor().advance_clock(AUTOSCROLL_INTERVAL);
        terminal.settle();
    }

    let scrolled = terminal.top_line();
    assert_ne!(scrolled, top);
    let selected = terminal.selected().unwrap();
    assert!(selected.starts_with(&scrolled), "{selected:?}");

    terminal.up(point(px(0.), px(-20.)), MouseButton::Left, plain());
    let after = terminal.top_line();
    terminal
        .cx
        .executor()
        .advance_clock(AUTOSCROLL_INTERVAL * 4);
    terminal.settle();
    assert_eq!(terminal.top_line(), after);
}

#[gpui::test]
fn a_release_that_never_arrives_ends_the_drag_at_the_next_move(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("hello world");
    let (from, to) = (at(&mut terminal, 0, 0), past(&mut terminal, 4, 0));
    terminal.down(from, MouseButton::Left, 1, plain());
    terminal.move_to(to, Some(MouseButton::Left), plain());

    let (away, further) = (past(&mut terminal, 8, 0), past(&mut terminal, 9, 0));
    terminal.move_to(away, None, plain());
    terminal.move_to(further, None, plain());
    // The drag is over, so this takes nothing in.
    terminal.move_to(further, Some(MouseButton::Left), plain());

    assert_eq!(terminal.selected().as_deref(), Some("hello"));
}

#[gpui::test]
fn a_program_that_tracks_the_mouse_gets_presses_drags_and_releases(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("hello world\x1b[?1002h\x1b[?1006h");
    let (from, to) = (at(&mut terminal, 2, 0), at(&mut terminal, 4, 1));

    terminal.down(from, MouseButton::Left, 1, plain());
    terminal.move_to(to, Some(MouseButton::Left), plain());
    // Off the grid the report stays on its edge.
    terminal.move_to(point(px(-50.), to.y), Some(MouseButton::Left), plain());
    terminal.up(to, MouseButton::Left, plain());

    assert_eq!(
        terminal.writes(),
        [
            "\x1b[<0;3;1M",
            "\x1b[<32;5;2M",
            "\x1b[<32;1;2M",
            "\x1b[<0;5;2m"
        ]
    );
    assert_eq!(terminal.selected(), None);

    for (button, code) in [(MouseButton::Middle, 1), (MouseButton::Right, 2)] {
        terminal.down(from, button, 1, plain());
        terminal.up(from, button, plain());
        assert_eq!(
            terminal.writes(),
            [format!("\x1b[<{code};3;1M"), format!("\x1b[<{code};3;1m")]
        );
    }
}

#[gpui::test]
fn any_motion_tracking_hears_the_pointer_without_a_button(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("\x1b[?1003h\x1b[?1006h");
    let (first, second) = (at(&mut terminal, 2, 0), at(&mut terminal, 3, 0));

    terminal.move_to(first, None, plain());
    terminal.move_to(first, None, plain());
    terminal.move_to(second, None, Modifiers::shift());
    terminal.move_to(second, None, plain());

    assert_eq!(terminal.writes(), ["\x1b[<35;3;1M", "\x1b[<35;4;1M"]);
}

#[gpui::test]
fn a_position_replayed_without_a_button_does_not_release_it(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("\x1b[?1002h\x1b[?1006h");
    let (seen, from) = (at(&mut terminal, 0, 0), at(&mut terminal, 2, 0));
    let (to, further) = (at(&mut terminal, 4, 0), at(&mut terminal, 6, 0));
    terminal.move_to(seen, None, plain());
    terminal.down(from, MouseButton::Right, 1, plain());
    terminal.move_to(to, Some(MouseButton::Right), plain());

    // The renderer does this after a layout, to work out what is hovered: it
    // repeats where it last saw the pointer with no button, not where it is.
    terminal.move_to(seen, None, plain());
    terminal.move_to(seen, None, plain());
    assert_eq!(terminal.writes(), ["\x1b[<2;3;1M", "\x1b[<34;5;1M"]);

    // A pointer that moves on without the button has let go of it.
    terminal.move_to(further, None, plain());
    assert_eq!(terminal.writes(), ["\x1b[<2;7;1m"]);
}

#[gpui::test]
fn shift_takes_the_mouse_back_from_a_program_to_select(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("hello world\x1b[?1002h\x1b[?1006h");
    let (from, to) = (at(&mut terminal, 0, 0), past(&mut terminal, 4, 0));

    terminal.drag(from, to, Modifiers::shift());

    assert_eq!(terminal.writes(), Vec::<String>::new());
    assert_eq!(terminal.selected().as_deref(), Some("hello"));

    // A press of the program's clears it.
    terminal.click(from, 1, plain());
    assert_eq!(terminal.selected(), None);
}

#[gpui::test]
fn shift_over_a_tracking_program_does_not_extend_from_an_earlier_click(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("hello world\r\nagain there");
    let click = at(&mut terminal, 2, 0);
    terminal.click(click, 1, plain());
    terminal.program("\x1b[?1000h\x1b[?1006h");
    let (from, to) = (at(&mut terminal, 0, 1), past(&mut terminal, 4, 1));

    terminal.drag(from, to, Modifiers::shift());

    assert_eq!(terminal.selected().as_deref(), Some("again"));
}

#[gpui::test]
fn each_shift_drag_over_a_tracking_program_selects_afresh(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("hello world\r\nagain there\x1b[?1000h\x1b[?1006h");
    let (from, to) = (at(&mut terminal, 0, 0), past(&mut terminal, 4, 0));
    terminal.drag(from, to, Modifiers::shift());
    let (from, to) = (at(&mut terminal, 6, 1), past(&mut terminal, 10, 1));

    terminal.drag(from, to, Modifiers::shift());

    assert_eq!(terminal.selected().as_deref(), Some("there"));
    assert_eq!(terminal.writes(), Vec::<String>::new());
}

#[gpui::test]
fn right_and_middle_presses_leave_a_selection_alone(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("hello world");
    let word = at(&mut terminal, 1, 0);
    terminal.click(word, 2, plain());

    for button in [MouseButton::Right, MouseButton::Middle] {
        terminal.down(word, button, 1, plain());
        terminal.up(word, button, plain());
    }

    assert_eq!(terminal.selected().as_deref(), Some("hello"));
    assert_eq!(terminal.writes(), Vec::<String>::new());
}

#[gpui::test]
fn a_press_focuses_the_terminal(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    let controller = terminal.controller.clone();
    terminal.cx.update(|window, cx| controller.blur(window, cx));
    terminal.settle();
    let position = at(&mut terminal, 1, 0);

    terminal.down(position, MouseButton::Right, 1, plain());

    assert_eq!(terminal.press("l"), "l");
}

#[gpui::test]
fn the_edit_commands_copy_paste_and_select_all(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("first\r\nsecond");
    terminal.clipboard("pasted");

    assert!(!terminal.edit(EditCommand::Copy));
    assert_eq!(terminal.copy().as_deref(), Some("pasted"));

    terminal.edit(EditCommand::Paste);
    assert_eq!(terminal.input(), "pasted");

    terminal.edit(EditCommand::SelectAll);
    assert_eq!(terminal.selections(), [true]);
    assert!(terminal.edit(EditCommand::Copy));
    assert_eq!(terminal.copy().as_deref(), Some("first\nsecond"));
}

#[gpui::test]
fn a_right_press_selects_the_word_under_it_for_the_menu(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("hello world  \x1b[?1000h\x1b[?1006h");
    let (first, second) = (at(&mut terminal, 1, 0), at(&mut terminal, 8, 0));
    let blank = at(&mut terminal, 20, 0);

    // The program is told too.
    terminal.down(first, MouseButton::Right, 1, plain());
    assert_eq!(terminal.selected().as_deref(), Some("hello"));
    assert_eq!(terminal.input(), "\x1b[<2;2;1M");
    terminal.up(first, MouseButton::Right, plain());
    terminal.program("\x1b[?1000l");

    terminal.down(second, MouseButton::Right, 1, plain());
    assert_eq!(terminal.selected().as_deref(), Some("world"));
    terminal.up(second, MouseButton::Right, plain());

    // One the pointer is on stays, and so does any where there is no word.
    terminal.edit(EditCommand::SelectAll);
    for position in [second, blank] {
        terminal.down(position, MouseButton::Right, 1, plain());
        assert_eq!(terminal.selected().as_deref(), Some("hello world"));
        terminal.up(position, MouseButton::Right, plain());
    }
}

#[gpui::test]
fn option_and_a_click_bring_the_cursor_there(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("$ hello");
    let target = at(&mut terminal, 4, 0);

    terminal.click(target, 1, Modifiers::alt());
    assert_eq!(terminal.input(), "\x1b[D\x1b[D\x1b[D");
    terminal.program("\x1b[?1h\x1b[3D");
    let end = at(&mut terminal, 7, 0);
    terminal.click(end, 1, Modifiers::alt());
    assert_eq!(terminal.input(), "\x1bOC\x1bOC\x1bOC");

    // Not after a drag, a wait or a scroll.
    let from = at(&mut terminal, 2, 0);
    terminal.drag(from, target, Modifiers::alt());
    assert_eq!(terminal.input(), "");
    terminal.down(target, MouseButton::Left, 1, Modifiers::alt());
    terminal
        .cx
        .executor()
        .advance_clock(Duration::from_millis(600));
    terminal.up(target, MouseButton::Left, Modifiers::alt());
    assert_eq!(terminal.input(), "");
    terminal.fill_scrollback();
    terminal.scroll(lines(3.), plain());
    terminal.click(target, 1, Modifiers::alt());
    assert_eq!(terminal.input(), "");
}

#[gpui::test]
fn option_and_a_drag_select_a_block(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("one two\r\nabc def");
    let (from, to) = (at(&mut terminal, 1, 0), past(&mut terminal, 2, 1));

    terminal.drag(from, to, Modifiers::alt());

    assert_eq!(terminal.selected().as_deref(), Some("ne\nbc"));
}

#[gpui::test]
fn the_menu_offers_copy_with_a_selection(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("text");
    let offered = |copy| {
        Some([
            (MenuCommand::Copy, copy),
            (MenuCommand::Paste, true),
            (MenuCommand::SelectAll, true),
        ])
    };
    assert_eq!(terminal.controller.menu(), offered(false));

    terminal.edit(EditCommand::SelectAll);
    assert_eq!(terminal.controller.menu(), offered(true));
}

#[gpui::test]
fn a_second_button_releases_the_first_before_it_presses(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("\x1b[?1002h\x1b[?1006h");
    let position = at(&mut terminal, 2, 0);

    terminal.down(position, MouseButton::Left, 1, plain());
    terminal.down(position, MouseButton::Right, 1, plain());
    terminal.up(position, MouseButton::Left, plain());
    terminal.up(position, MouseButton::Right, plain());

    assert_eq!(
        terminal.writes(),
        [
            "\x1b[<0;3;1M",
            "\x1b[<0;3;1m",
            "\x1b[<2;3;1M",
            "\x1b[<2;3;1m"
        ]
    );
}

#[gpui::test]
fn a_button_let_go_while_the_view_is_hidden_is_released_on_return(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("\x1b[?1003h\x1b[?1006h");
    let (from, to) = (at(&mut terminal, 2, 0), at(&mut terminal, 3, 0));
    let further = at(&mut terminal, 4, 0);
    terminal.down(from, MouseButton::Left, 1, plain());
    let surface = terminal
        .node
        .read_with(terminal.cx, |node, _| node.surface.clone());

    for presented in [false, true] {
        surface.update(terminal.cx, |surface, cx| {
            surface.set_presented(presented, cx);
            cx.notify();
        });
        terminal.settle();
    }
    terminal.move_to(to, None, plain());
    terminal.move_to(further, None, plain());

    assert_eq!(terminal.writes(), ["\x1b[<0;3;1M", "\x1b[<0;5;1m"]);
}
