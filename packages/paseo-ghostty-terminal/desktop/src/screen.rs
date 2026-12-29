//! An owned copy of the viewport, which the painter reads without holding up the
//! parser. Ghostty's dirty flags have one consumer, and this is it: every view of
//! a session paints from the same screen and tells what changed by comparing rows.

use std::ops::Range;
use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame as Pixels, RgbaImage};
use paseo_ghostty_vt::{
    CellStyle, CellWidth, Cursor, Dirty, Frame, MatchSpan, PictureId, Placement, Rgb, RowId,
    Scrollbar, Tile, Underline,
};

/// Marks a cell that part of an image goes in. The color and the accents of the
/// character say which part, and it is not for reading.
const IMAGE_PLACEHOLDER: char = '\u{10EEEE}';

/// How selected and found cells are painted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Highlight {
    /// 0xAARRGGBB, over the cells' own fill.
    pub background: u32,
    /// The color of selected text. `None` leaves each character its own.
    pub foreground: Option<Rgb>,
    /// The outline of a match, and its mark next to the scrollbar.
    pub found: Rgb,
    /// The outline of the selected match.
    pub found_selected: Rgb,
}

/// What the session knows of the viewport that a frame does not say.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Viewport {
    pub highlight: Highlight,
    /// Whether anything is selected, in view or not.
    pub has_selection: bool,
    /// The viewport's place in the scrollback, once there is one.
    pub scrollbar: Option<Scrollbar>,
    /// Whether a program tracks the mouse.
    pub mouse_tracking: bool,
    /// The size of a cell that images are placed by.
    pub cell: (u32, u32),
    /// What find has found, while it is open.
    pub found: Option<Arc<Found>>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Found {
    /// The matches in view.
    pub spans: Vec<MatchSpan>,
    pub total: usize,
    /// The selected match, counted from the newest.
    pub selected: Option<usize>,
    /// The rows with a match, from the top of the scrollback. None on the
    /// alternate screen, which has no scrollback.
    pub rows: Arc<[u32]>,
}

#[derive(Debug, PartialEq)]
pub struct Screen {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor_color: Option<Rgb>,
    pub cursor: Cursor,
    /// Top to bottom. A row that did not change is the same `Arc` as before,
    /// even if it scrolled.
    pub rows: Vec<Arc<Row>>,
    /// The selected columns of each row. Kept apart from `rows`, so that a
    /// selection never costs a row its layout.
    pub selected: Vec<Option<Range<u16>>>,
    /// The images in view, in the order to draw them.
    pub images: Arc<[Image]>,
    images_generation: u64,
    /// The images that [`Row::tiles`] in view are parts of.
    tiled_images: Vec<TiledImage>,
    pub viewport: Viewport,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Image {
    pub placement: Placement,
    /// The same allocation for as long as its pixels are the same.
    pub picture: Arc<RenderImage>,
}

/// An image that is in cells, as tiles.
#[derive(Clone, Debug, PartialEq)]
pub struct TiledImage {
    number: u32,
    pub picture: Arc<RenderImage>,
    /// How large a tile is, in the picture's own pixels.
    pub tile: (f32, f32),
}

/// Neighboring tiles of an image in neighboring cells.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TileRun {
    pub columns: Range<u16>,
    pub first: Tile,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Row {
    id: RowId,
    text: String,
    cells: Vec<Cell>,
    tiles: Vec<TileRun>,
}

#[derive(Debug, Eq, PartialEq)]
struct Cell {
    /// Where the cell's text ends in [`Row::text`].
    text_end: u32,
    width: CellWidth,
    foreground: Rgb,
    background: Option<Rgb>,
    style: CellStyle,
}

/// One cell of a [`Row`].
#[derive(Clone, Copy, Debug)]
pub struct ScreenCell<'a> {
    pub column: u16,
    /// The grapheme cluster. Empty for a blank cell.
    pub text: &'a str,
    pub width: CellWidth,
    /// The text color, before faint or inverse are applied.
    pub foreground: Rgb,
    /// `None` when the cell has the terminal's own background.
    pub background: Option<Rgb>,
    pub style: CellStyle,
}

impl ScreenCell<'_> {
    /// The columns it covers: two for a wide character.
    pub fn columns(&self) -> Range<u16> {
        let width = if self.width == CellWidth::Wide { 2 } else { 1 };
        self.column..self.column + width
    }
}

impl Row {
    pub fn columns(&self) -> u16 {
        self.cells.len() as u16
    }

    pub fn cells(&self) -> impl Iterator<Item = ScreenCell<'_>> {
        let mut start = 0;
        self.cells.iter().zip(0u16..).map(move |(cell, column)| {
            let text: Range<usize> = start..cell.text_end as usize;
            start = text.end;
            ScreenCell {
                column,
                text: &self.text[text],
                width: cell.width,
                foreground: cell.foreground,
                background: cell.background,
                style: cell.style,
            }
        })
    }

    pub fn cell(&self, column: u16) -> Option<ScreenCell<'_>> {
        self.cells().nth(usize::from(column))
    }

    pub fn tiles(&self) -> &[TileRun] {
        &self.tiles
    }

    /// The columns to highlight for a selection from `first` through `last`,
    /// taking wide characters whole.
    pub fn highlighted(&self, first: u16, last: u16) -> Range<u16> {
        let width = |column: u16| self.cells.get(usize::from(column)).map(|cell| cell.width);
        let start = first - u16::from(width(first) == Some(CellWidth::SpacerTail) && first > 0);
        let end = last + 1 + u16::from(width(last) == Some(CellWidth::Wide));
        start..end
    }
}

impl Screen {
    /// Copies what changed since `previous` and marks the terminal clean.
    pub fn capture(
        frame: &mut Frame<'_>,
        previous: Option<&Arc<Screen>>,
        viewport: Viewport,
    ) -> Arc<Screen> {
        let dirty = frame.dirty();
        let colors = frame.colors();
        let (foreground, background) = (colors.foreground, colors.background);
        let cursor_color = colors.cursor;
        let cursor = frame.cursor();
        let previous_rows = previous.map_or(&[][..], |screen| &screen.rows);

        let mut rows = Vec::with_capacity(previous_rows.len());
        let mut selected = Vec::with_capacity(previous_rows.len());
        let mut source = frame.rows();
        while let Some(mut row) = source.next() {
            let id = row.id();
            let selection = row.selection();
            let mut push = |row: Arc<Row>| {
                selected.push(selection.map(|(first, last)| row.highlighted(first, last)));
                rows.push(row);
            };
            let in_place = previous_rows.get(usize::from(row.index()));
            let untouched = dirty != Dirty::Full && !row.is_dirty();
            if let Some(same) = in_place.filter(|old| untouched && old.id == id) {
                push(same.clone());
                continue;
            }
            let hyperlinks = row.may_have_hyperlinks();
            let mut text = String::new();
            let mut cells = Vec::new();
            let mut tiles: Vec<TileRun> = Vec::new();
            let mut row_cells = row.cells();
            while let Some(cell) = row_cells.next() {
                let start = text.len();
                cell.text(&mut text);
                if text[start..].starts_with(IMAGE_PLACEHOLDER) {
                    text.truncate(start);
                }
                if let Some(tile) = cell.tile(&text[start..]) {
                    text.truncate(start);
                    add_tile(&mut tiles, cells.len() as u16, tile);
                }
                let mut style = cell.style();
                // What Paseo's other terminals mark a hyperlink (OSC 8) with.
                if hyperlinks && cell.is_hyperlink() {
                    style.underline = Underline::Dashed;
                }
                cells.push(Cell {
                    text_end: text.len() as u32,
                    width: cell.width(),
                    foreground: cell.foreground(),
                    background: cell.background(),
                    style,
                });
            }
            let copy = Row {
                id,
                text,
                cells,
                tiles,
            };
            // A full repaint marks everything dirty; only real changes should
            // cost a new layout.
            let unchanged = in_place
                .filter(|old| old.id == id)
                .or_else(|| previous_rows.iter().find(|old| old.id == id))
                .filter(|old| ***old == copy);
            push(unchanged.cloned().unwrap_or_else(|| Arc::new(copy)));
        }
        let images_generation = frame.images_generation();
        let images = match previous {
            Some(previous) if previous.images_generation == images_generation => {
                previous.images.clone()
            }
            _ => images(frame, previous.map_or(&[], |previous| &previous.images)),
        };
        let tiled_images = tiled_images(frame, &rows, previous);
        frame.mark_clean();

        let screen = Screen {
            foreground,
            background,
            cursor_color,
            cursor,
            rows,
            selected,
            images,
            images_generation,
            tiled_images,
            viewport,
        };
        match previous {
            Some(previous) if **previous == screen => previous.clone(),
            _ => Arc::new(screen),
        }
    }

    /// The image that a tile is part of, unless it is gone.
    pub fn tiled_image(&self, tile: Tile) -> Option<&TiledImage> {
        self.tiled_images
            .iter()
            .find(|image| image.number == tile.picture)
    }

    /// What is drawn of images of either kind.
    pub fn pictures(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        let placed = self.images.iter().map(|image| &image.picture);
        placed.chain(self.tiled_images.iter().map(|image| &image.picture))
    }
}

fn add_tile(tiles: &mut Vec<TileRun>, column: u16, tile: Tile) {
    if let Some(run) = tiles.last_mut() {
        let next = Tile {
            column: run.first.column + run.columns.len() as u32,
            ..run.first
        };
        if run.columns.end == column && next == tile {
            run.columns.end += 1;
            return;
        }
    }
    tiles.push(TileRun {
        columns: column..column + 1,
        first: tile,
    });
}

/// The images of `frame`, taking from `previous` those it still shows.
fn images(frame: &mut Frame<'_>, previous: &[Image]) -> Arc<[Image]> {
    let mut images: Vec<Image> = Vec::new();
    for placement in frame.images() {
        let same = |image: &&Image| image.placement.picture == placement.picture;
        let known = images.iter().chain(previous).find(same);
        let picture = match known {
            Some(image) => Some(image.picture.clone()),
            None => picture(frame, placement.picture),
        };
        images.extend(picture.map(|picture| Image { placement, picture }));
    }
    images.into()
}

fn picture(frame: &Frame<'_>, id: PictureId) -> Option<Arc<RenderImage>> {
    let picture = frame.picture(id)?;
    render_image(picture.width, picture.height, picture.to_bgra())
}

/// The images that the tiles in `rows` are parts of, taking from `previous` those
/// it has.
fn tiled_images(
    frame: &Frame<'_>,
    rows: &[Arc<Row>],
    previous: Option<&Arc<Screen>>,
) -> Vec<TiledImage> {
    let mut images: Vec<TiledImage> = Vec::new();
    for run in rows.iter().flat_map(|row| &row.tiles) {
        let number = run.first.picture;
        if images.iter().any(|image| image.number == number) {
            continue;
        }
        let known = previous.and_then(|previous| previous.tiled_image(run.first));
        images.extend(known.cloned().or_else(|| {
            let image = frame.tiled_picture(number)?;
            let picture = render_image(image.width, image.height, image.pixels.clone())?;
            Some(TiledImage {
                number,
                picture,
                tile: image.tile,
            })
        }));
    }
    images
}

/// `pixels` have blue where the type says red, as the renderer expects.
fn render_image(width: u32, height: u32, pixels: Vec<u8>) -> Option<Arc<RenderImage>> {
    let pixels = RgbaImage::from_raw(width, height, pixels)?;
    Some(Arc::new(RenderImage::new(vec![Pixels::new(pixels)])))
}

#[cfg(test)]
mod tests {
    use paseo_ghostty_vt::{CellSize, Palette, Terminal};

    use super::*;
    use crate::session::tests::options;

    fn terminal(output: &str) -> Terminal {
        let mut terminal = Terminal::new(options()).unwrap();
        terminal.write(output.as_bytes());
        terminal
    }

    fn capture(terminal: &mut Terminal, previous: Option<&Arc<Screen>>) -> Arc<Screen> {
        Screen::capture(
            &mut terminal.frame().unwrap(),
            previous,
            Viewport::default(),
        )
    }

    const CELL: CellSize = CellSize {
        width: 8.,
        height: 16.,
        scale: 1.,
    };

    fn text(row: &Row) -> String {
        row.cells()
            .map(|cell| if cell.text.is_empty() { " " } else { cell.text })
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    /// The rows of `after` that are not the same allocation as any in `before`.
    fn replaced(before: &Screen, after: &Screen) -> Vec<String> {
        after
            .rows
            .iter()
            .filter(|row| !before.rows.iter().any(|old| Arc::ptr_eq(old, row)))
            .map(|row| text(row))
            .collect()
    }

    #[test]
    fn only_the_rows_that_changed_are_copied() {
        let mut terminal = terminal("one\r\ntwo\r\nthree");
        let first = capture(&mut terminal, None);

        terminal.write(b"\x1b[2;1HTWO");
        let second = capture(&mut terminal, Some(&first));

        assert_eq!(replaced(&first, &second), ["TWO"]);
        assert_eq!(terminal.frame().unwrap().dirty(), Dirty::Clean);
    }

    #[test]
    fn a_row_that_scrolls_is_not_copied_again() {
        let lines: Vec<String> = (0..24).map(|line| format!("line {line}")).collect();
        let mut terminal = terminal(&lines.join("\r\n"));
        let first = capture(&mut terminal, None);

        terminal.write(b"\r\nnext");
        let second = capture(&mut terminal, Some(&first));

        assert_eq!(replaced(&first, &second), ["next"]);
        assert!(Arc::ptr_eq(&second.rows[0], &first.rows[1]));
    }

    #[test]
    fn a_theme_change_copies_only_the_rows_it_recolors() {
        // The first row chooses both its colors in every cell, the second only
        // some of them.
        let mut terminal = terminal(&format!(
            "\x1b[38;2;1;2;3;48;2;4;5;6m{:80}\x1b[0m\r\n\x1b[38;2;1;2;3mfixed\x1b[0m\r\nplain",
            "kept"
        ));
        let first = capture(&mut terminal, None);

        let palette = Palette {
            foreground: Rgb { r: 9, g: 9, b: 9 },
            background: Rgb { r: 1, g: 1, b: 1 },
            ..Palette::default()
        };
        terminal.set_palette(&palette).unwrap();
        let second = capture(&mut terminal, Some(&first));

        assert_eq!(second.background, palette.background);
        assert!(Arc::ptr_eq(&second.rows[0], &first.rows[0]));
        let cell = second.rows[2].cell(0).unwrap();
        assert_eq!(cell.foreground, palette.foreground);
    }

    #[test]
    fn a_reset_terminal_leaves_no_stale_rows() {
        let mut terminal = terminal("stale\r\ntext");
        let first = capture(&mut terminal, None);

        terminal.reset();
        let second = capture(&mut terminal, Some(&first));

        assert!(second.rows.iter().all(|row| text(row).is_empty()));
    }

    #[test]
    fn a_selection_is_read_without_copying_rows_again() {
        let mut terminal = terminal("ab 漢字\r\nnext");
        let first = capture(&mut terminal, None);
        assert_eq!(first.selected, vec![None; 24]);

        terminal.selection().select_cells((0, 0), (1, 3));
        let second = capture(&mut terminal, Some(&first));

        // A wide character at the end is highlighted across both its columns.
        assert_eq!(second.selected[..3], [Some(0..80), Some(0..4), None]);
        assert!(replaced(&first, &second).is_empty());

        terminal.selection().clear();
        let third = capture(&mut terminal, Some(&second));
        assert_eq!(third.selected, vec![None; 24]);
    }

    #[test]
    fn hyperlinks_are_underlined_with_dashes() {
        let mut terminal = terminal("a\x1b]8;;https://a.test\x1b\\b\x1b]8;;\x1b\\\x1b[4mc");
        let screen = capture(&mut terminal, None);
        let underline = |column| screen.rows[0].cell(column).unwrap().style.underline;

        assert_eq!(
            [0, 1, 2].map(underline),
            [Underline::None, Underline::Dashed, Underline::Single]
        );
    }

    /// One image of `color`, 8 by 8, over 2 columns and a row.
    fn image(control: &str, color: &str) -> String {
        format!(
            "\x1b_Ga=T,f=24,s=8,v=8,c=2,r=1,{control};{}\x1b\\",
            color.repeat(64)
        )
    }

    #[test]
    fn a_picture_is_converted_once_however_it_moves() {
        let mut terminal = terminal("");
        terminal.set_cell_size(CELL).unwrap();
        terminal.write(image("i=1", "AQID").as_bytes());
        let first = capture(&mut terminal, None);
        assert_eq!(first.images.len(), 1);
        assert_eq!(
            first.images[0].picture.as_bytes(0).unwrap()[..4],
            [3, 2, 1, 255]
        );

        terminal.write(b"text");
        let typed = capture(&mut terminal, Some(&first));
        assert!(Arc::ptr_eq(&typed.images, &first.images));

        terminal.write(format!("\x1b[5;5H{}", "\x1b_Ga=p,i=1,p=2,c=4,r=2\x1b\\").as_bytes());
        let second = capture(&mut terminal, Some(&typed));
        assert_eq!(second.images.len(), 2);
        for image in second.images.iter() {
            assert!(Arc::ptr_eq(&image.picture, &first.images[0].picture));
        }

        terminal.write(image("i=1", "BAUG").as_bytes());
        let third = capture(&mut terminal, Some(&second));
        assert_ne!(third.images[0].picture, first.images[0].picture);
    }

    #[test]
    fn a_cell_that_holds_part_of_an_image_has_no_text() {
        let mut terminal = terminal("");
        terminal.set_cell_size(CELL).unwrap();
        terminal.write(image("i=1,U=1", "AQID").as_bytes());
        terminal.write("a\x1b[38;5;1m\u{10EEEE}\u{305}\u{305}\u{10EEEE}\x1b[mb".as_bytes());
        let screen = capture(&mut terminal, None);

        assert_eq!(text(&screen.rows[0]), "a  b");
        let placement = &screen.images[0].placement;
        assert_eq!((placement.column, placement.columns), (1, 2));
    }

    #[test]
    fn an_image_in_cells_is_kept_as_long_as_one_of_them_is_in_view() {
        let mut terminal = terminal("");
        terminal.set_cell_size(CELL).unwrap();
        // 20 by 20 pixels, which takes three columns and two rows.
        terminal.write(b"ab\x1bPq\"1;1;20;20!20~\x1b\\\x1b[1;4Hc");
        let first = capture(&mut terminal, None);
        assert_eq!(text(&first.rows[0]), "ab c");
        let runs = |row: &Row| -> Vec<_> {
            let run = |run: &TileRun| (run.columns.clone(), run.first.column, run.first.row);
            row.tiles().iter().map(run).collect()
        };
        assert_eq!(runs(&first.rows[0]), [(2..3, 0, 0), (4..5, 2, 0)]);
        assert_eq!(runs(&first.rows[1]), [(2..5, 0, 1)]);
        let image = first.tiled_image(first.rows[0].tiles()[0].first).unwrap();
        assert_eq!(image.tile, (8., 16.));

        terminal.write(b"\x1b[H\x1b[K");
        let second = capture(&mut terminal, Some(&first));
        let pictures: Vec<_> = second.pictures().collect();
        assert!(matches!(pictures[..], [picture] if Arc::ptr_eq(picture, &image.picture)));

        terminal.write(b"\x1b[J");
        assert_eq!(capture(&mut terminal, Some(&second)).pictures().count(), 0);
    }

    #[test]
    fn a_cursor_move_alone_is_a_new_screen_with_the_same_rows() {
        let mut terminal = terminal("abc");
        let first = capture(&mut terminal, None);
        assert!(Arc::ptr_eq(&first, &capture(&mut terminal, Some(&first))));

        terminal.write(b"\x1b[H");
        let second = capture(&mut terminal, Some(&first));

        assert_eq!(second.cursor.position.unwrap().column, 0);
        assert!(replaced(&first, &second).is_empty());
    }
}
