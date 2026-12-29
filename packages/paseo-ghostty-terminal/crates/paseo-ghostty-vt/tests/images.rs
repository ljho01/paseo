mod support;

use paseo_ghostty_vt::{
    Click, ImageLayer, Placement, Pointer, SurfaceGeometry, Terminal, Tile, TiledPicture,
};
use support::{cell, pixels, screen, terminal, write_lines};

/// A terminal with 10 by 20 pixels to a cell.
fn with_cells(cols: u16, rows: u16) -> Terminal {
    let mut terminal = terminal(cols, rows);
    terminal.set_cell_size(cell(10., 20.)).unwrap();
    terminal
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes
        .chunks(3)
        .flat_map(|chunk| {
            let mut group = [0; 4];
            group[1..=chunk.len()].copy_from_slice(chunk);
            let group = u32::from_be_bytes(group);
            (0..4).map(move |digit| match digit <= chunk.len() {
                true => char::from(DIGITS[(group >> (18 - 6 * digit)) as usize & 63]),
                false => '=',
            })
        })
        .collect()
}

fn send(terminal: &mut Terminal, control: &str, payload: &[u8]) {
    let payload = base64(payload);
    terminal.write(format!("\x1b_G{control};{payload}\x1b\\").as_bytes());
}

/// Shows an image of one color, `width` by `height`.
fn show(terminal: &mut Terminal, control: &str, width: usize, height: usize) {
    let control = format!("a=T,f=24,s={width},v={height},{control}");
    send(terminal, &control, &[1, 2, 3].repeat(width * height));
}

fn placements(terminal: &mut Terminal) -> Vec<Placement> {
    terminal.frame().unwrap().images()
}

/// The size and the pixels of the only image.
fn picture(terminal: &mut Terminal) -> Option<(u32, u32, Vec<u8>)> {
    let mut frame = terminal.frame().unwrap();
    let placement = frame.images().pop()?;
    let picture = frame.picture(placement.picture)?;
    Some((picture.width, picture.height, picture.to_bgra()))
}

fn png(color: png::ColorType, data: &[u8]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, 2, 1);
    encoder.set_color(color);
    if color == png::ColorType::Indexed {
        encoder.set_palette(vec![9, 8, 7, 6, 5, 4]);
    }
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(data).unwrap();
    drop(writer);
    file
}

#[test]
fn an_image_goes_where_the_cursor_is_and_moves_it() {
    let mut terminal = with_cells(20, 10);
    terminal.write(b"\r\nab");
    show(&mut terminal, "i=1", 25, 41);
    terminal.write(b"!");

    let images = placements(&mut terminal);
    let [image] = &images[..] else {
        panic!("{images:?}");
    };
    assert_eq!((image.column, image.row), (2, 1));
    assert_eq!((image.columns, image.rows), (3, 3));
    assert_eq!((image.size, image.source_size), ((25, 41), (25, 41)));
    assert_eq!(image.layer, ImageLayer::AboveText);
    assert_eq!(support::screen(&mut terminal)[3].trim_end(), "     !");
}

#[test]
fn an_image_fills_the_cells_it_is_given() {
    let mut terminal = with_cells(20, 10);
    show(&mut terminal, "i=1,c=4,r=2,X=3,Y=5", 8, 8);
    show(&mut terminal, "i=2,c=4,x=2,y=1,w=4,h=2", 8, 8);

    let images = placements(&mut terminal);
    // An offset takes from the image, not from the cells after it.
    assert_eq!(images[0].offset, (3, 5));
    assert_eq!(images[0].size, (37, 35));
    // The other side keeps the shape of what is shown.
    assert_eq!(images[1].size, (40, 20));
    assert_eq!(images[1].source_origin, (2, 1));
    assert_eq!(images[1].source_size, (4, 2));
}

#[test]
fn images_scroll_with_the_text_and_can_start_above_the_viewport() {
    let mut terminal = with_cells(20, 4);
    show(&mut terminal, "i=1", 10, 60);
    let first = terminal.frame().unwrap().images_generation();
    assert_eq!(terminal.frame().unwrap().images_generation(), first);

    terminal.write(b"\r\n\r\n");
    assert_eq!(placements(&mut terminal)[0].row, -1);
    assert_ne!(terminal.frame().unwrap().images_generation(), first);

    write_lines(&mut terminal, 5);
    assert!(placements(&mut terminal).is_empty());
    terminal.scroll_to(0);
    assert_eq!(placements(&mut terminal)[0].row, 0);
}

#[test]
fn images_are_drawn_from_the_bottom_up() {
    let mut terminal = with_cells(20, 10);
    for (id, z) in [(1, 5), (2, -1), (3, 0), (4, -2_000_000_000), (5, -7)] {
        show(&mut terminal, &format!("i={id},z={z},C=1"), 10 * id, 10);
    }

    let order: Vec<_> = placements(&mut terminal)
        .iter()
        .map(|image| (image.size.0 / 10, image.layer))
        .collect();
    assert_eq!(
        order,
        [
            (4, ImageLayer::BelowBackground),
            (5, ImageLayer::BelowText),
            (2, ImageLayer::BelowText),
            (3, ImageLayer::AboveText),
            (1, ImageLayer::AboveText),
        ]
    );
}

#[test]
fn pixels_of_every_format_are_read_alike() {
    for (control, payload) in [
        ("f=24,s=2,v=1", vec![1, 2, 3, 4, 5, 6]),
        ("f=100", png(png::ColorType::Rgb, &[1, 2, 3, 4, 5, 6])),
    ] {
        let mut terminal = with_cells(20, 10);
        send(&mut terminal, &format!("a=T,{control}"), &payload);
        let expected = (2, 1, vec![3, 2, 1, 255, 6, 5, 4, 255]);
        assert_eq!(picture(&mut terminal), Some(expected), "{control}");
    }

    let rgba = [1, 2, 3, 4, 5, 6, 7, 8];
    for (control, payload) in [
        ("f=32,s=2,v=1", rgba.to_vec()),
        ("f=100", png(png::ColorType::Rgba, &rgba)),
    ] {
        let mut terminal = with_cells(20, 10);
        send(&mut terminal, &format!("a=T,{control}"), &payload);
        let expected = (2, 1, vec![3, 2, 1, 4, 7, 6, 5, 8]);
        assert_eq!(picture(&mut terminal), Some(expected), "{control}");
    }
}

#[test]
fn every_kind_of_png_is_decoded() {
    for (color, data, expected) in [
        (
            png::ColorType::Grayscale,
            vec![1, 2],
            [1, 1, 1, 255, 2, 2, 2, 255],
        ),
        (
            png::ColorType::GrayscaleAlpha,
            vec![1, 2, 3, 4],
            [1, 1, 1, 2, 3, 3, 3, 4],
        ),
        (
            png::ColorType::Indexed,
            vec![1, 0],
            [4, 5, 6, 255, 7, 8, 9, 255],
        ),
    ] {
        let mut terminal = with_cells(20, 10);
        send(&mut terminal, "a=T,f=100", &png(color, &data));
        let expected = Some((2, 1, expected.to_vec()));
        assert_eq!(picture(&mut terminal), expected, "{color:?}");
    }
}

#[test]
fn a_broken_png_shows_nothing_and_says_so() {
    let mut terminal = with_cells(20, 10);
    let mut file = png(png::ColorType::Rgb, &[1, 2, 3, 4, 5, 6]);
    file.truncate(40);
    send(&mut terminal, "a=T,f=100,i=7", &file);

    assert!(placements(&mut terminal).is_empty());
    let reply = String::from_utf8(terminal.take_replies()).unwrap();
    assert!(reply.starts_with("\x1b_Gi=7;E"), "{reply:?}");
}

#[test]
fn new_pixels_have_a_new_name() {
    let mut terminal = with_cells(20, 10);
    show(&mut terminal, "i=1", 10, 10);
    let first = placements(&mut terminal)[0].picture;
    assert_eq!(placements(&mut terminal)[0].picture, first);

    show(&mut terminal, "i=1", 20, 10);
    assert_ne!(placements(&mut terminal)[0].picture, first);
    assert!(terminal.frame().unwrap().picture(first).is_none());
}

#[test]
fn deleting_or_resetting_takes_images_away() {
    for clear in ["\x1b_Ga=d\x1b\\", "\x1b[2J", "\x1bc"] {
        let mut terminal = with_cells(20, 10);
        show(&mut terminal, "i=1", 10, 10);
        assert_eq!(placements(&mut terminal).len(), 1);
        terminal.write(clear.as_bytes());
        assert!(placements(&mut terminal).is_empty(), "{clear:?}");
    }
}

#[test]
fn programs_hear_about_their_images_and_nothing_else() {
    let mut terminal = with_cells(20, 10);
    // Device attributes, status and colors: the host answers these.
    terminal.write(b"\x1b[c\x1b[6n\x1b]10;?\x07");
    assert!(terminal.take_replies().is_empty());

    send(&mut terminal, "a=q,i=31,s=1,v=1,f=24", &[0, 0, 0]);
    assert_eq!(terminal.take_replies(), b"\x1b_Gi=31;OK\x1b\\");
    assert!(terminal.take_replies().is_empty());
}

/// The program can run on another machine.
#[test]
fn an_image_cannot_name_a_local_file() {
    for medium in ["f", "t", "s"] {
        let mut terminal = with_cells(20, 10);
        let control = format!("a=T,f=24,s=1,v=1,i=1,t={medium}");
        send(&mut terminal, &control, b"/etc/hosts");
        assert!(placements(&mut terminal).is_empty(), "{medium}");
        let reply = String::from_utf8(terminal.take_replies()).unwrap();
        assert!(reply.starts_with("\x1b_Gi=1;E"), "{reply:?}");
    }
}

#[test]
fn a_font_of_another_size_keeps_images_on_their_cells() {
    let mut terminal = with_cells(20, 10);
    show(&mut terminal, "i=1,c=4,r=2", 8, 8);
    terminal.set_cell_size(cell(12., 24.)).unwrap();
    assert_eq!(placements(&mut terminal)[0].size, (48, 48));
}

/// An image in Sixel, all red.
fn sixel(width: u32, height: u32) -> String {
    let bands = format!("!{width}~-").repeat(height.div_ceil(6) as usize);
    format!("\x1bPq\"1;1;{width};{height}#1;2;100;0;0{bands}\x1b\\")
}

/// An image in a file, with iTerm2's protocol.
fn file(options: &str, width: u32, height: u32) -> String {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    let data = [1, 2, 3].repeat((width * height) as usize);
    writer.write_image_data(&data).unwrap();
    drop(writer);
    let file = base64(&file);
    format!("\x1b]1337;File=inline=1;{options}:{file}\x07")
}

/// The tiles in view, with the column and the row that each is in.
fn tiles(terminal: &mut Terminal) -> Vec<(u16, u16, Tile)> {
    let mut tiles = Vec::new();
    let mut frame = terminal.frame().unwrap();
    let mut rows = frame.rows();
    while let Some(mut row) = rows.next() {
        let index = row.index();
        let mut cells = row.cells();
        let mut column = 0;
        while let Some(cell) = cells.next() {
            let mut text = String::new();
            cell.text(&mut text);
            tiles.extend(cell.tile(&text).map(|tile| (column, index, tile)));
            column += 1;
        }
    }
    tiles
}

/// The parts of images in view, row by row, with a dot for any other cell and
/// each tile as its column in the image.
fn tiled(terminal: &mut Terminal) -> Vec<String> {
    let cols = usize::from(terminal.cols());
    let mut rows = vec![".".repeat(cols); usize::from(terminal.rows())];
    for (column, row, tile) in tiles(terminal) {
        let at = usize::from(column);
        let digit = char::from_digit(tile.column % 10, 10).unwrap();
        rows[usize::from(row)].replace_range(at..=at, &digit.to_string());
    }
    rows
}

/// The pixels of the last image in view.
fn tiled_picture(terminal: &mut Terminal) -> TiledPicture {
    let (_, _, tile) = tiles(terminal).pop().expect("an image in view");
    let frame = terminal.frame().unwrap();
    frame.tiled_picture(tile.picture).unwrap().clone()
}

fn answer(terminal: &mut Terminal, question: &str) -> String {
    terminal.write(question.as_bytes());
    String::from_utf8(terminal.take_replies()).unwrap()
}

#[test]
fn a_sixel_image_leaves_the_cursor_on_its_last_row_below_its_start() {
    let mut terminal = with_cells(8, 5);
    terminal.write(format!("a\r\nbc{}", sixel(25, 41)).as_bytes());
    assert_eq!(terminal.cursor_cell(), (3, 2));
    assert_eq!(
        tiled(&mut terminal),
        ["........", "..012...", "..012...", "..012...", "........"]
    );
    let rows: Vec<_> = tiles(&mut terminal)
        .iter()
        .map(|(_, _, tile)| tile.row)
        .collect();
    assert_eq!(rows, [0, 0, 0, 1, 1, 1, 2, 2, 2]);

    let picture = tiled_picture(&mut terminal);
    assert_eq!((picture.width, picture.height), (25, 41));
    assert_eq!(picture.tile, (10., 20.));
    assert_eq!(picture.pixels[..4], [0, 0, 255, 255]);
}

#[test]
fn an_image_file_leaves_the_cursor_behind_its_end() {
    let mut terminal = with_cells(8, 5);
    terminal.write(format!("a{}!", file("width=3;height=2", 9, 9)).as_bytes());
    // The width decides, so it is as high as wide.
    assert_eq!(
        tiled(&mut terminal)[..3],
        [".012....", ".012....", "........"]
    );
    assert_eq!(screen(&mut terminal)[1].chars().last(), Some('!'));
    assert_eq!(tiled_picture(&mut terminal).pixels[..4], [3, 2, 1, 255]);
}

#[test]
fn an_image_file_can_come_in_parts() {
    let whole = file("", 20, 20);
    let (_, data) = whole.trim_end_matches('\x07').split_once(':').unwrap();
    let (first, second) = data.split_at(21);
    let mut terminal = with_cells(8, 5);
    terminal.write(b"\x1b]1337;MultipartFile=inline=1\x07");
    for part in [first, second] {
        terminal.write(format!("\x1b]1337;FilePart={part}\x07").as_bytes());
    }
    assert!(tiles(&mut terminal).is_empty());
    terminal.write(b"\x1b]1337;FileEnd\x07");
    assert_eq!(tiled(&mut terminal)[..2], ["01......", "........"]);
}

#[test]
fn an_image_can_be_decoded_apart_from_the_terminal() {
    let png = base64(&png(png::ColorType::Rgb, &[1, 2, 3, 4, 5, 6]));
    let (first, second) = png.split_at(8);
    for image in [
        sixel(10, 20),
        file("", 10, 20),
        format!("\x1b_Ga=T,f=100,m=1;{first}\x1b\\\x1b_Gm=0;{second}\x1b\\"),
    ] {
        let mut terminal = with_cells(8, 5);
        let output = format!("a{image}b");
        let mut rest = output.as_bytes();
        let encoded = terminal.write_until_image(&mut rest).unwrap();
        assert_eq!(screen(&mut terminal)[0], "a");
        assert!(tiles(&mut terminal).is_empty() && placements(&mut terminal).is_empty());

        terminal.show_image(encoded.decode());
        let shown = tiles(&mut terminal).len() + placements(&mut terminal).len();
        assert_eq!(shown, 1, "{image:?}");
        assert!(terminal.write_until_image(&mut rest).is_none());
        assert!(rest.is_empty());
        assert!(screen(&mut terminal).concat().ends_with('b'));
    }
}

#[test]
fn a_png_that_is_broken_leaves_the_rest_alone() {
    let mut terminal = with_cells(8, 5);
    terminal.write(b"a\x1b_Ga=T,f=100;AAAA\x1b\\b\x1b_Ga=T,f=100,m=1;AAAA\x1b\\c");
    assert!(placements(&mut terminal).is_empty());
    assert_eq!(screen(&mut terminal)[0], "abc");
}

#[test]
fn an_image_scrolls_the_screen_and_is_cut_off_at_its_right_edge() {
    let mut terminal = with_cells(4, 3);
    terminal.write(format!("a\r\nb\r\ncd{}", sixel(100, 40)).as_bytes());
    assert_eq!(tiled(&mut terminal), ["....", "..01", "..01"]);
    assert_eq!(screen(&mut terminal)[0], "b");
    assert_eq!(terminal.cursor_cell(), (2, 2));

    terminal.scroll_to(0);
    assert_eq!(tiled(&mut terminal), ["....", "....", "..01"]);
}

#[test]
fn what_is_written_over_an_image_takes_its_place() {
    let mut terminal = with_cells(8, 4);
    terminal.write(format!("{}\x1b[2;2Hxy\x1b[3;3H\x1b[K", sixel(50, 60)).as_bytes());
    assert_eq!(
        tiled(&mut terminal),
        ["01234...", "0..34...", "01......", "........"]
    );
    terminal.write(b"\x1b[2J");
    assert!(tiles(&mut terminal).is_empty());
}

#[test]
fn a_program_goes_on_in_the_style_it_had() {
    let styles = [
        "1;3;4:3;9;53;38;5;3;48;2;1;2;3;58;5;7",
        "2;5;7;38;2;9;8;7",
        "8;4;48;5;200",
    ];
    for style in styles {
        let mut terminal = with_cells(8, 4);
        terminal.write(format!("\x1b[{style}mx{}\r\nx", sixel(10, 10)).as_bytes());
        let mut found = Vec::new();
        let mut frame = terminal.frame().unwrap();
        let mut rows = frame.rows();
        while let Some(mut row) = rows.next() {
            let mut cells = row.cells();
            let cell = cells.next().unwrap();
            found.push((cell.style(), cell.foreground(), cell.background()));
        }
        assert_eq!(found[0], found[1], "{style}");
        assert_ne!(found[0], found[2], "{style}");
    }
}

#[test]
fn what_a_sixel_image_does_not_draw_has_the_background_of_the_text() {
    for (style, transparency, expected) in [
        ("", "", [0, 0, 0, 255]),
        ("\x1b[48;2;1;2;3m", "", [3, 2, 1, 255]),
        ("\x1b[38;2;1;2;3;7m", "0;2", [3, 2, 1, 255]),
        ("\x1b[48;2;1;2;3m", "0;1", [0, 0, 0, 0]),
    ] {
        let mut terminal = with_cells(8, 4);
        terminal.write(format!("{style}\x1bP{transparency}q?~\x1b\\").as_bytes());
        let picture = tiled_picture(&mut terminal);
        assert_eq!(picture.pixels[..4], expected, "{style:?} {transparency:?}");
    }
}

#[test]
fn an_image_is_blank_where_text_is_read() {
    let mut terminal = with_cells(8, 4);
    terminal.write(format!("a{}\r\nb", sixel(25, 40)).as_bytes());
    let geometry = SurfaceGeometry {
        screen_width: 80,
        screen_height: pixels(80),
        cell_width: pixels(10),
        cell_height: pixels(20),
        padding_top: 0,
        padding_bottom: 0,
        padding_left: 0,
        padding_right: 0,
    };
    let mut selection = terminal.selection();
    selection.press(Pointer { x: 1., y: 1. }, &geometry, Click::Single);
    selection.drag(Pointer { x: 79., y: 79. }, &geometry, false);
    assert_eq!(selection.text().unwrap(), "a\n\nb");
    assert_eq!(terminal.line(0).text, "a");
}

#[test]
fn a_font_of_another_size_keeps_a_tile_in_its_cell() {
    let mut terminal = with_cells(8, 4);
    terminal.write(sixel(25, 40).as_bytes());
    let before = tiles(&mut terminal);
    terminal.set_cell_size(cell(12.5, 24.5)).unwrap();
    assert_eq!(tiles(&mut terminal), before);
    assert_eq!(tiled_picture(&mut terminal).tile, (10., 20.));
    // The next image is measured by the new cells, which need not be whole.
    terminal.write(format!("\x1b[H{}", sixel(26, 49)).as_bytes());
    assert_eq!(
        tiled(&mut terminal)[..3],
        ["012.....", "012.....", "........"]
    );
}

#[test]
fn the_oldest_images_make_room_for_new_ones() {
    let mut terminal = with_cells(8, 4);
    // Two of them are all there is room for.
    let large = "\x1b[H\x1bPq\"1;1;4096;4096?\x1b\\";
    terminal.write(large.as_bytes());
    let first = tiles(&mut terminal)[0].2.picture;
    terminal.write(sixel(10, 10).as_bytes());
    terminal.write(large.as_bytes());
    let last = tiles(&mut terminal)[0].2.picture;

    let frame = terminal.frame().unwrap();
    let is_kept = |picture| frame.tiled_picture(picture).is_some();
    assert_eq!([first, first + 1, last].map(is_kept), [false, true, true]);
}

#[test]
fn a_program_can_ask_how_large_things_are() {
    let mut terminal = terminal(80, 24);
    terminal.set_cell_size(cell(7.5, 15.5)).unwrap();
    for (question, expected) in [
        ("\x1b[14t", "\x1b[4;372;600t"),
        ("\x1b[14;2t", ""),
        ("\x1b[18t", "\x1b[8;24;80t"),
        (
            "\x1b]1337;ReportCellSize\x07",
            "\x1b]1337;ReportCellSize=15.500;7.500;2.000\x1b\\",
        ),
        ("\x1b[?1;1;0S", "\x1b[?1;0;4096S"),
        ("\x1b[?2;1;0S", "\x1b[?2;0;600;372S"),
        ("\x1b[?2;4;0S", "\x1b[?2;0;4096;4096S"),
        ("\x1b[?3;1;0S", "\x1b[?3;1S"),
    ] {
        assert_eq!(answer(&mut terminal, question), expected, "{question:?}");
    }
    terminal.set_cell_size(cell(8., 17.)).unwrap();
    assert_eq!(answer(&mut terminal, "\x1b[16t"), "\x1b[6;17;8t");
}
