//! Finding text: the shortcut that asks for it and what is said of the matches.

use super::*;
use crate::surface::FindResult;

fn result(index: usize, count: usize) -> Output {
    Output::Find(FindResult {
        index: Some(index),
        count,
        limited: false,
        covered: false,
    })
}

#[gpui::test]
fn the_shortcut_asks_the_app_for_find(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);

    assert_eq!(terminal.press("ctrl-f"), "");
    assert_eq!(terminal.events(), [Output::FindRequest]);
}

#[gpui::test]
fn matches_are_counted_from_the_oldest_as_they_change(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("one\r\ntwo one\r\n");

    terminal.session.find("one", None).unwrap();
    terminal.settle();
    assert_eq!(terminal.events(), [result(1, 2)]);

    terminal.program("one");
    assert_eq!(terminal.events(), [result(1, 3)]);
    terminal.program("\r\n");
    assert_eq!(terminal.events(), []);

    terminal.session.end_find().unwrap();
    terminal.settle();
    assert_eq!(terminal.events(), [Output::Find(FindResult::default())]);
}

#[gpui::test]
fn a_match_under_the_find_field_is_called_covered(cx: &mut TestAppContext) {
    let mut terminal = mount(cx);
    terminal.program("one\x1b[1;45Hone\x1b[20;45Hone");
    let surface = terminal
        .node
        .read_with(terminal.cx, |node, _| node.surface.clone());
    surface.update(terminal.cx, |surface, cx| {
        surface.set_find_field(100., 40., cx)
    });

    let mut covered = Vec::new();
    terminal.session.find("one", None).unwrap();
    for _ in 0..3 {
        terminal.settle();
        for event in terminal.events() {
            let Output::Find(result) = event else {
                panic!("{event:?}");
            };
            covered.push((result.index, result.covered));
        }
        let older = Some(paseo_ghostty_vt::Direction::Older);
        terminal.session.find("one", older).unwrap();
    }

    assert_eq!(
        covered,
        [(Some(2), false), (Some(1), true), (Some(0), false)]
    );
}
