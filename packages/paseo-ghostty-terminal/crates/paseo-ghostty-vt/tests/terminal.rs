mod support;

use paseo_ghostty_vt::{
    CellWidth, CharacterWidths, InputModes, MouseFormat, MouseTracking, Rgb, Terminal,
    TerminalOptions, WorkingDirectory,
};
use support::{cursor_column, options, screen, terminal, write_lines};

fn with_widths(character_widths: CharacterWidths) -> Terminal {
    let mut options = options(20, 3);
    options.character_widths = character_widths;
    Terminal::new(options).unwrap()
}

/// The columns a string advances the cursor by.
fn advance(terminal: &mut Terminal, text: &str) -> u16 {
    terminal.write(b"\x1b[2J\x1b[H");
    terminal.write(text.as_bytes());
    cursor_column(terminal)
}

#[test]
fn character_widths_choose_between_graphemes_and_codepoints() {
    let mut graphemes = with_widths(CharacterWidths::Graphemes);
    let mut legacy = with_widths(CharacterWidths::Legacy);
    for (text, by_grapheme, by_codepoint) in [
        ("👨\u{200d}👩\u{200d}👧", 2, 6),
        ("❤\u{fe0f}", 2, 1),
        ("漢字", 4, 4),
        ("e\u{301}", 1, 1),
    ] {
        assert_eq!(advance(&mut graphemes, text), by_grapheme, "{text:?}");
        assert_eq!(advance(&mut legacy, text), by_codepoint, "{text:?}");
    }
}

#[test]
fn character_widths_survive_a_reset() {
    for (widths, heart) in [
        (CharacterWidths::Graphemes, 2),
        (CharacterWidths::Legacy, 1),
    ] {
        let mut terminal = with_widths(widths);
        terminal.write(b"\x1bc");
        assert_eq!(advance(&mut terminal, "❤\u{fe0f}"), heart, "{widths:?}");
        terminal.reset();
        assert_eq!(advance(&mut terminal, "❤\u{fe0f}"), heart, "{widths:?}");
    }
}

#[test]
fn a_cell_holds_its_whole_grapheme_cluster() {
    let mut terminal = terminal(20, 2);
    let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦".to_owned();
    let stacked = "\u{301}".repeat(100);
    terminal.write(format!("{family}a{stacked}").as_bytes());
    // Ghostty keeps 64 codepoints after the first and drops the rest.
    let kept = format!("a{}", "\u{301}".repeat(64));

    let mut frame = terminal.frame().unwrap();
    let mut rows = frame.rows();
    let mut row = rows.next().unwrap();
    let mut cells = row.cells();
    let mut seen = Vec::new();
    for _ in 0..3 {
        let cell = cells.next().unwrap();
        let mut text = String::new();
        cell.text(&mut text);
        seen.push((text, cell.width()));
    }
    assert_eq!(
        seen,
        [
            (family, CellWidth::Wide),
            (String::new(), CellWidth::SpacerTail),
            (kept, CellWidth::Narrow),
        ]
    );
}

#[test]
fn sequences_may_be_split_across_writes() {
    let mut terminal = terminal(20, 2);
    for byte in "\x1b[38;2;1;2;3mé\x1b[0m!".bytes() {
        terminal.write(&[byte]);
    }
    assert_eq!(screen(&mut terminal)[0], "é!");

    let mut frame = terminal.frame().unwrap();
    let default = frame.colors().foreground;
    let mut rows = frame.rows();
    let mut row = rows.next().unwrap();
    let mut cells = row.cells();
    assert_eq!(cells.next().unwrap().foreground(), Rgb { r: 1, g: 2, b: 3 });
    assert_eq!(cells.next().unwrap().foreground(), default);
}

#[test]
fn reset_clears_the_screen_scrollback_and_modes() {
    let mut terminal = terminal(20, 3);
    let modes = terminal.input_modes();
    write_lines(&mut terminal, 10);
    terminal.write(b"\x1b[?2004h\x1b[?1049h\x1b[?1049l");

    terminal.reset();

    assert_eq!(screen(&mut terminal), ["", "", ""]);
    assert_eq!(terminal.scrollbar().total, 3);
    assert_eq!(terminal.input_modes(), modes);
    assert_eq!((terminal.cols(), terminal.rows()), (20, 3));
}

#[test]
fn resizing_reflows_the_primary_screen() {
    let mut terminal = terminal(10, 4);
    terminal.write(b"abcdefghijklmno");
    assert_eq!(screen(&mut terminal)[..2], ["abcdefghij", "klmno"]);

    terminal.resize(20, 4).unwrap();
    assert_eq!(screen(&mut terminal)[..2], ["abcdefghijklmno", ""]);

    terminal.resize(5, 4).unwrap();
    assert_eq!(screen(&mut terminal)[..3], ["abcde", "fghij", "klmno"]);
    assert_eq!((terminal.cols(), terminal.rows()), (5, 4));
    assert!(terminal.resize(0, 4).is_err());
}

#[test]
fn the_viewport_scrolls_through_scrollback() {
    let mut terminal = terminal(20, 3);
    write_lines(&mut terminal, 10);
    assert!(terminal.is_at_bottom());

    terminal.scroll_delta(-4);
    assert!(!terminal.is_at_bottom());
    assert_eq!(screen(&mut terminal), ["line 3", "line 4", "line 5"]);
    let scrollbar = terminal.scrollbar();
    assert_eq!(
        (scrollbar.total, scrollbar.offset, scrollbar.visible),
        (10, 3, 3)
    );

    terminal.scroll_to_bottom();
    assert!(terminal.is_at_bottom());
    assert_eq!(screen(&mut terminal), ["line 7", "line 8", "line 9"]);
}

#[test]
fn scrollback_is_capped_by_lines() {
    let mut options = options(80, 24);
    options.scrollback_lines = 1_000;
    let mut limited = Terminal::new(options.clone()).unwrap();
    write_lines(&mut limited, 50_000);
    let total = limited.scrollbar().total;
    // Whole pages are freed, so the count lands within a page of the limit.
    assert!((500..1_600).contains(&total), "{total}");

    options.scrollback_lines = 0;
    let mut none = Terminal::new(options).unwrap();
    write_lines(&mut none, 5_000);
    assert_eq!(none.scrollbar().total, 24);
}

#[test]
fn scrollback_is_capped_by_bytes() {
    let mut options = options(200, 24);
    options.scrollback_lines = usize::MAX;
    let mut terminal = Terminal::new(options).unwrap();
    let line = format!("{}\r\n", "x".repeat(199));
    for _ in 0..100 {
        terminal.write(line.repeat(1_000).as_bytes());
    }
    // 100,000 rows of 200 cells would take about 160 MiB.
    let total = terminal.scrollbar().total;
    assert!((1_000..20_000).contains(&total), "{total}");
}

#[test]
fn the_alternate_screen_leaves_the_primary_screen_alone() {
    let mut terminal = terminal(20, 3);
    terminal.write(b"shell");
    assert!(!terminal.input_modes().alternate_screen);

    terminal.write(b"\x1b[?1049h\x1b[Heditor");
    assert!(terminal.input_modes().alternate_screen);
    assert_eq!(screen(&mut terminal)[0], "editor");

    terminal.write(b"\x1b[?1049l");
    assert!(!terminal.input_modes().alternate_screen);
    assert_eq!(screen(&mut terminal)[0], "shell");
}

/// Each mode alone, so no two can be mistaken for each other.
#[test]
fn input_modes_follow_the_program() {
    let mut terminal = terminal(20, 3);
    let idle = terminal.input_modes();
    assert_eq!(
        idle,
        InputModes {
            bracketed_paste: false,
            focus_reporting: false,
            mouse_tracking: MouseTracking::None,
            mouse_format: MouseFormat::X10,
            alternate_screen: false,
            alternate_scroll: true,
            kitty_keyboard_flags: 0,
        }
    );
    let tracking = |mouse_tracking| InputModes {
        mouse_tracking,
        ..idle
    };
    let format = |mouse_format| InputModes {
        mouse_format,
        ..idle
    };
    let paste = InputModes {
        bracketed_paste: true,
        ..idle
    };
    let focus = InputModes {
        focus_reporting: true,
        ..idle
    };
    let no_alternate_scroll = InputModes {
        alternate_scroll: false,
        ..idle
    };
    let kitty = InputModes {
        kitty_keyboard_flags: 5,
        ..idle
    };
    for (enable, disable, modes) in [
        ("?2004h", "?2004l", paste),
        ("?1004h", "?1004l", focus),
        ("?1007l", "?1007h", no_alternate_scroll),
        (">5u", "<u", kitty),
        ("?9h", "?9l", tracking(MouseTracking::X10)),
        ("?1000h", "?1000l", tracking(MouseTracking::Normal)),
        ("?1002h", "?1002l", tracking(MouseTracking::Button)),
        ("?1003h", "?1003l", tracking(MouseTracking::Any)),
        ("?1005h", "?1005l", format(MouseFormat::Utf8)),
        ("?1006h", "?1006l", format(MouseFormat::Sgr)),
        ("?1015h", "?1015l", format(MouseFormat::Urxvt)),
        ("?1016h", "?1016l", format(MouseFormat::SgrPixels)),
    ] {
        terminal.write(format!("\x1b[{enable}").as_bytes());
        assert_eq!(terminal.input_modes(), modes, "{enable}");
        terminal.write(format!("\x1b[{disable}").as_bytes());
        assert_eq!(terminal.input_modes(), idle, "{disable}");
    }
}

/// There is no way to reply: the API has no channel back to the pty. What a test
/// can see is that queries neither print nor change anything.
#[test]
fn queries_print_nothing_and_change_nothing() {
    let mut terminal = terminal(40, 3);
    let modes = terminal.input_modes();
    terminal.write(
        b"\x1b[c\x1b[>c\x1b[5n\x1b[6n\x1b[?u\x1b[?2027$p\x1b[18t\x05\
          \x1b]10;?\x07\x1b]11;?\x07\x1b]12;?\x07\x1b]4;1;?\x07ok",
    );
    assert_eq!(screen(&mut terminal), ["ok", "", ""]);
    assert_eq!(terminal.input_modes(), modes);
}

#[test]
fn title_and_working_directory_follow_the_shell() {
    let mut terminal = terminal(20, 3);
    assert_eq!(terminal.title(), "");
    assert_eq!(terminal.working_directory(), None);

    terminal.write(b"\x1b]2;build\x07\x1b]7;file://localhost/tmp/my%20repo\x1b\\");
    assert_eq!(terminal.title(), "build");
    let local = WorkingDirectory {
        host: None,
        path: "/tmp/my repo".to_owned(),
    };
    assert_eq!(terminal.working_directory(), Some(local));

    terminal.write(b"\x1b]7;file://build-box/home\x07");
    let remote = WorkingDirectory {
        host: Some("build-box".to_owned()),
        path: "/home".to_owned(),
    };
    assert_eq!(terminal.working_directory(), Some(remote));
}

/// Row, column, text and hyperlink.
type Placed = (i64, u16, String, Option<String>);

/// The line's text, and what is in its cells.
fn line(terminal: &Terminal, row: u16) -> (String, Vec<Placed>) {
    let line = terminal.line(row);
    let mut start = 0;
    let cells = line
        .cells
        .iter()
        .map(|cell| {
            let text = line.text[start..cell.text_end].to_owned();
            start = cell.text_end;
            let link = cell.hyperlink.map(|link| line.hyperlinks[link].clone());
            (cell.row, cell.column, text, link)
        })
        .collect();
    (line.text, cells)
}

#[test]
fn a_line_is_read_whole_across_the_rows_it_wraps_over() {
    let mut terminal = terminal(4, 3);
    terminal.write("top\r\nab 漢c \r\nlast\r\n".as_bytes());

    // The wide character did not fit on the first row, and the row above is out
    // of view.
    let (text, cells) = line(&terminal, 0);
    assert_eq!(text, "ab 漢c");
    let places: Vec<_> = cells
        .iter()
        .map(|cell| (cell.0, cell.1, &*cell.2))
        .collect();
    assert_eq!(
        places,
        [
            (-1, 0, "a"),
            (-1, 1, "b"),
            (-1, 2, " "),
            (0, 0, "漢"),
            (0, 2, "c")
        ]
    );
    assert_eq!(line(&terminal, 1).0, "last");
    assert_eq!(line(&terminal, 2).0, "");
}

#[test]
fn a_line_says_where_its_hyperlinks_lead() {
    let mut terminal = terminal(20, 3);
    terminal.write(b"a\x1b]8;;https://a.test/\x1b\\b c\x1b]8;;file:///d\x1b\\d\x1b]8;;\x1b\\e");

    let links: Vec<_> = line(&terminal, 0)
        .1
        .into_iter()
        .map(|cell| cell.3)
        .collect();
    let [first, second] = ["https://a.test/", "file:///d"].map(|uri| Some(uri.to_owned()));
    assert_eq!(
        links,
        [None, first.clone(), first.clone(), first, second, None]
    );
}

#[test]
fn a_program_can_write_the_clipboard() {
    let mut terminal = terminal(20, 3);
    assert_eq!(terminal.take_clipboard_write(), None);

    terminal.write(b"\x1b]52;c;aGVs");
    assert_eq!(terminal.take_clipboard_write(), None);
    terminal.write("bG8g7ZWc\x07".as_bytes());
    assert_eq!(terminal.take_clipboard_write().as_deref(), Some("hello 한"));
    assert_eq!(terminal.take_clipboard_write(), None);

    // Neither a query nor another clipboard is a write.
    terminal.write(b"\x1b]52;c;?\x07\x1b]52;p;aGVsbG8=\x07");
    assert_eq!(terminal.take_clipboard_write(), None);
    assert_eq!(screen(&mut terminal), ["", "", ""]);
}

#[test]
fn the_scrollback_limit_can_change() {
    let mut terminal = Terminal::new(TerminalOptions {
        scrollback_lines: 0,
        ..options(20, 3)
    })
    .unwrap();
    write_lines(&mut terminal, 100);
    assert_eq!(terminal.scrollbar().total, 3);

    terminal.set_scrollback_lines(10_000).unwrap();
    write_lines(&mut terminal, 5_000);
    let total = terminal.scrollbar().total;
    assert!(total > 4_000, "{total}");

    terminal.set_scrollback_lines(100).unwrap();
    write_lines(&mut terminal, 5_000);
    assert!(terminal.scrollbar().total < total);
}

#[test]
fn the_viewport_scrolls_to_a_row() {
    let mut terminal = terminal(20, 3);
    write_lines(&mut terminal, 100);

    terminal.scroll_to(40);
    assert_eq!(terminal.scrollbar().offset, 40);
    assert_eq!(screen(&mut terminal)[0], "line 40");
    terminal.scroll_to(1_000);
    assert!(terminal.is_at_bottom());
}

#[test]
fn output_can_leave_the_viewport_where_it_is() {
    let mut terminal = terminal(20, 3);
    write_lines(&mut terminal, 10);

    // Without a new line there is nothing to stay behind of.
    terminal.in_place(|it| it.write(b"!"));
    assert!(terminal.is_at_bottom());
    terminal.in_place(|it| it.write(b"\r\nnext\r\nnext"));
    assert_eq!(screen(&mut terminal), ["line 7", "line 8", "line 9!"]);
    terminal.in_place(|it| it.write(b"\r\nnext"));
    assert_eq!(screen(&mut terminal)[0], "line 7");

    // The rows it was on can be gone from the history.
    terminal.scroll_to_bottom();
    terminal.set_scrollback_lines(100).unwrap();
    terminal.in_place(|it| it.write("more\r\n".repeat(20_000).as_bytes()));
    assert_eq!(terminal.scrollbar().offset, 0);
}

#[test]
fn characters_are_counted_by_their_first_column() {
    let mut terminal = terminal(20, 2);
    terminal.write("a한글 b".as_bytes());
    assert_eq!(terminal.count_characters(0, 0..7), 5);
    assert_eq!(terminal.count_characters(0, 2..4), 1);
    assert_eq!(terminal.count_characters(0, 6..20), 14);
}
