//! Images that programs send as Sixel or with iTerm2's protocol, which the
//! library does not know.
//!
//! Such an image belongs to the text it is among: each cell it covers holds a
//! tile of it, which goes where the cell goes and is gone when the program writes
//! something else there. So the grid says what is where, with a character for
//! every tile. The pixels are kept here.

mod bitmap;
mod iterm;
mod scanner;
mod sixel;

use std::borrow::Cow;
use std::collections::VecDeque;
use std::fmt::Write as _;

use self::bitmap::{Bitmap, PIXEL_LIMIT};
use self::iterm::{Options, Room};
use self::scanner::{Command, Piece, Request, Scanner};
use self::sixel::Registers;
use crate::ffi;
use crate::images::{DecodedPng, IMAGE_BYTE_LIMIT};
use crate::render::Cell;
use crate::selectors::TerminalData;
use crate::terminal::{Rgb, Terminal};

/// The character for a tile in the first column of an image. Those after it, in
/// the last of Unicode's private areas, stand for the columns after that one.
const FIRST_TILE: char = '\u{10F000}';
const LAST_TILE: char = '\u{10FFFD}';

/// The part of an image that a cell holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    /// See [`crate::Frame::tiled_picture`].
    pub picture: u32,
    pub column: u32,
    pub row: u32,
}

/// The pixels that tiles are parts of. New pixels have a new number.
#[derive(Clone, Debug, PartialEq)]
pub struct TiledPicture {
    number: u32,
    /// In logical pixels.
    pub width: u32,
    pub height: u32,
    /// The size of a tile, which is that of a cell when the image came.
    pub tile: (f32, f32),
    /// Four bytes for each pixel: blue, green, red and alpha.
    pub pixels: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct Tiles {
    scanner: Scanner,
    registers: Registers,
    /// An image file that comes in parts.
    file: Option<(Options, Vec<u8>)>,
    /// The PNG file that comes with the Kitty protocol, for it to be decoded before the
    /// library asks for that.
    png: Option<Vec<u8>>,
    /// Oldest first.
    pictures: VecDeque<TiledPicture>,
    last_number: u32,
}

impl Tiles {
    pub(crate) fn picture(&self, number: u32) -> Option<&TiledPicture> {
        self.pictures
            .iter()
            .find(|picture| picture.number == number)
    }

    /// Keeps the image and returns its number. The oldest go to make room.
    fn keep(&mut self, image: Bitmap, tile: (f32, f32)) -> u32 {
        let mut bytes = image.pixels.len();
        let kept = self.pictures.iter().rev().take_while(|picture| {
            bytes += picture.pixels.len();
            bytes <= IMAGE_BYTE_LIMIT
        });
        let dropped = self.pictures.len() - kept.count();
        self.pictures.drain(..dropped);
        // A color holds 24 bits of it, and there are never as many images.
        self.last_number = (self.last_number + 1) & 0xFF_FFFF;
        self.pictures.push_back(TiledPicture {
            number: self.last_number,
            width: image.width,
            height: image.height,
            tile,
            pixels: image.pixels,
        });
        self.last_number
    }
}

impl Cell<'_> {
    /// The part of an image that the cell holds in place of `text`, which is what
    /// [`Self::text`] gave.
    pub fn tile(&self, text: &str) -> Option<Tile> {
        let character = text.chars().next().filter(|first| is_tile(*first))?;
        Some(Tile {
            picture: number(self.foreground()),
            column: character as u32 - FIRST_TILE as u32,
            row: number(self.style().underline_color?),
        })
    }
}

pub(crate) fn is_tile(character: char) -> bool {
    (FIRST_TILE..=LAST_TILE).contains(&character)
}

/// `text` as it reads, with blanks for the tiles of images.
pub(crate) fn without_tiles(text: Cow<'_, str>) -> Cow<'_, str> {
    if !text.contains(is_tile) {
        return text;
    }
    let text = text.replace(is_tile, " ");
    let lines: Vec<_> = text.split('\n').map(str::trim_end).collect();
    lines.join("\n").into()
}

/// A number that a color stands for.
fn number(color: Rgb) -> u32 {
    u32::from_be_bytes([0, color.r, color.g, color.b])
}

fn color(number: u32) -> String {
    let [_, r, g, b] = number.to_be_bytes();
    format!("2;{r};{g};{b}")
}

/// Where the cursor goes once an image is placed. It is on the image's last row
/// either way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cursor {
    BelowStart,
    AfterEnd,
}

/// An image that came with the output, still to be decoded.
#[must_use = "the terminal waits for it"]
pub struct EncodedImage(Encoded);

enum Encoded {
    Sixel {
        data: Vec<u8>,
        fill: [u8; 4],
        registers: Registers,
    },
    File {
        data: Vec<u8>,
        options: Options,
        room: Room,
    },
    /// `sequence` is for the library, which asks for the image in `file` with it.
    Kitty { sequence: Vec<u8>, file: Vec<u8> },
}

/// An image to give to [`Terminal::show_image`].
#[must_use = "the terminal waits for it"]
pub struct DecodedImage(Decoded);

enum Decoded {
    Sixel(Option<Bitmap>, Registers),
    File(Option<Bitmap>),
    Kitty(Vec<u8>, Option<DecodedPng>),
}

impl EncodedImage {
    /// Takes a while for a large image, and needs no terminal.
    pub fn decode(self) -> DecodedImage {
        DecodedImage(match self.0 {
            Encoded::Sixel {
                data,
                fill,
                mut registers,
            } => Decoded::Sixel(sixel::decode(&data, fill, &mut registers), registers),
            Encoded::File {
                data,
                options,
                room,
            } => Decoded::File(iterm::decode(&data, &options, room)),
            Encoded::Kitty { sequence, file } => {
                Decoded::Kitty(sequence, iterm::base64(&file).and_then(DecodedPng::decode))
            }
        })
    }
}

impl Terminal {
    /// [`Self::write`] up to the next image in `output`, whose front goes as far. The
    /// image has to be shown before more is written.
    pub fn write_until_image(&mut self, output: &mut &[u8]) -> Option<EncodedImage> {
        while let Some(piece) = self.tiles.scanner.next(output) {
            let image = match piece {
                Piece::Output(bytes) => {
                    self.feed(&bytes);
                    None
                }
                Piece::Request(request) => self.handle(request),
            };
            if image.is_some() {
                return image.map(EncodedImage);
            }
        }
        None
    }

    /// Puts what [`Self::write_until_image`] came to where it goes.
    pub fn show_image(&mut self, image: DecodedImage) {
        match image.0 {
            Decoded::Sixel(image, registers) => {
                self.tiles.registers = registers;
                if let Some(image) = image {
                    self.place(image, Cursor::BelowStart);
                }
            }
            Decoded::File(Some(image)) => self.place(image, Cursor::AfterEnd),
            Decoded::File(None) => {}
            Decoded::Kitty(sequence, png) => DecodedPng::offer(png, || self.feed(&sequence)),
        }
    }

    fn handle(&mut self, request: Request) -> Option<Encoded> {
        match request {
            Request::Sixel { parameters, data } => {
                let is_transparent = parameters.get(1) == Some(&1);
                let fill = if is_transparent {
                    [0; 4]
                } else {
                    self.pen_fill()
                };
                return Some(Encoded::Sixel {
                    data,
                    fill,
                    registers: std::mem::take(&mut self.tiles.registers),
                });
            }
            Request::Iterm { command, data } => return self.handle_file(command, data),
            Request::Kitty { data } => return self.handle_png(&data),
            Request::GraphicsAttributes(parameters) => self.report_attributes(&parameters),
            Request::WindowSize(parameters) => self.report_size(&parameters),
        }
        None
    }

    /// `data` is a sequence of the Kitty protocol with a part of a PNG file. Only the last
    /// one makes the library decode it.
    fn handle_png(&mut self, data: &[u8]) -> Option<Encoded> {
        let sequence = [b"\x1b_G", data, b"\x1b\\"].concat();
        if scanner::kitty_has(data, b"f=100") {
            self.tiles.png = Some(Vec::new());
        }
        let part = data.iter().position(|byte| *byte == b';');
        let part = part.map_or(&[][..], |at| &data[at + 1..]);
        match &mut self.tiles.png {
            Some(file) if file.len() + part.len() <= scanner::BODY_LIMIT => {
                file.extend_from_slice(part);
            }
            file => *file = None,
        }
        let more = scanner::kitty_has(data, b"m=1");
        match (!more).then(|| self.tiles.png.take()).flatten() {
            Some(file) => Some(Encoded::Kitty { sequence, file }),
            None => {
                self.feed(&sequence);
                None
            }
        }
    }

    fn handle_file(&mut self, command: Command, mut data: Vec<u8>) -> Option<Encoded> {
        match command {
            Command::File => {
                self.tiles.file = None;
                let colon = data.iter().position(|byte| *byte == b':')?;
                let options = Options::parse(&data[..colon]).filter(|options| options.inline)?;
                return Some(self.file(options, data.split_off(colon + 1)));
            }
            Command::MultipartFile => {
                self.tiles.file = Options::parse(&data).map(|options| (options, Vec::new()));
            }
            Command::FilePart => {
                if let Some((_, file)) = &mut self.tiles.file {
                    file.append(&mut data);
                    if file.len() > scanner::BODY_LIMIT {
                        self.tiles.file = None;
                    }
                }
            }
            Command::FileEnd => {
                let (options, file) = self.tiles.file.take()?;
                return Some(self.file(options, file));
            }
            Command::ReportCellSize => {
                let cell = self.cell_size();
                self.reply(&format!(
                    "\x1b]1337;ReportCellSize={:.3};{:.3};{:.3}\x1b\\",
                    cell.height, cell.width, cell.scale
                ));
            }
        }
        None
    }

    fn file(&self, options: Options, data: Vec<u8>) -> Encoded {
        let cell = self.cell_size();
        let room = Room {
            cell: (cell.width.into(), cell.height.into()),
            screen: self.screen_size(),
        };
        Encoded::File {
            data,
            options,
            room,
        }
    }

    /// Fills the cells from the cursor on with the tiles of `image`, scrolling
    /// for those below the screen. What is right of the screen is cut off.
    fn place(&mut self, image: Bitmap, cursor: Cursor) {
        let cell = self.cell_size();
        if cell.width <= 0. || cell.height <= 0. || image.height == 0 {
            return;
        }
        let columns = (image.width as f32 / cell.width).ceil() as u32;
        let rows = (image.height as f32 / cell.height).ceil() as u32;
        let picture = (columns > 0).then(|| self.tiles.keep(image, (cell.width, cell.height)));

        // A line that is full has the cursor behind its last cell.
        let is_full: bool = self.get(TerminalData::CURSOR_PENDING_WRAP);
        let start = u32::from(self.cursor_cell().1) + u32::from(is_full);
        let room = u32::from(self.cols()) - start;
        let first = FIRST_TILE as u32;
        let last = (first + columns.min(room)).min(LAST_TILE as u32 + 1);
        let tiles: String = (first..last).filter_map(char::from_u32).collect();

        let mut output = String::new();
        for row in 0..rows {
            if let Some(picture) = picture {
                let (picture, row) = (color(picture), color(row));
                let _ = write!(output, "\x1b[0;38;{picture};58;{row}m{tiles}");
            }
            let is_last = row + 1 == rows;
            if !is_last || cursor == Cursor::BelowStart {
                let _ = write!(output, "\x1b[{}G", start + 1);
            }
            if !is_last {
                output.push_str("\x1bD");
            }
        }
        output.push_str(&sgr(&self.get(TerminalData::PEN)));
        self.feed(output.as_bytes());
    }

    /// The background that text has now, as red, green, blue and alpha.
    fn pen_fill(&self) -> [u8; 4] {
        let pen: ffi::GhosttyStyle = self.get(TerminalData::PEN);
        let (color, default) = if pen.flags & ffi::GHOSTTY_STYLE_FLAG_INVERSE != 0 {
            (pen.fg_color, TerminalData::COLOR_FOREGROUND)
        } else {
            (pen.bg_color, TerminalData::COLOR_BACKGROUND)
        };
        // SAFETY: the tag says which union member the library wrote.
        let Rgb { r, g, b } = unsafe {
            match ffi::GhosttyStyleColorTag::from(color.tag) {
                ffi::GHOSTTY_STYLE_COLOR_PALETTE => {
                    let mut palette = [ffi::GhosttyColorRgb::default(); 256];
                    self.read(TerminalData::COLOR_PALETTE, &mut palette);
                    palette[usize::from(color.value.palette)]
                }
                ffi::GHOSTTY_STYLE_COLOR_RGB => color.value.rgb,
                _ => self.get(default),
            }
        }
        .into();
        [r, g, b, 255]
    }

    /// In logical pixels, which count as whole ones for programs.
    fn screen_size(&self) -> (f64, f64) {
        let cell = self.cell_size();
        (
            f64::from(cell.width) * f64::from(self.cols()),
            f64::from(cell.height) * f64::from(self.rows()),
        )
    }

    fn report_size(&mut self, parameters: &[u32]) {
        let (width, height) = self.screen_size();
        let cell = self.cell_size();
        match parameters {
            // The window with its frame, which is not told.
            [14, 2, ..] => {}
            [14, ..] => self.reply(&format!("\x1b[4;{height:.0};{width:.0}t")),
            [16, ..] => self.reply(&format!("\x1b[6;{:.0};{:.0}t", cell.height, cell.width)),
            _ => self.reply(&format!("\x1b[8;{};{}t", self.rows(), self.cols())),
        }
    }

    /// Answers what there is to know about Sixel. Nothing of it can be changed.
    fn report_attributes(&mut self, parameters: &[u32]) {
        const COLORS: u32 = 1;
        const SIZE: u32 = 2;
        const READ: u32 = 1;
        const READ_LIMIT: u32 = 4;

        let &[item, action, ..] = parameters else {
            return;
        };
        let largest = (PIXEL_LIMIT as f64).sqrt();
        let (width, height) = self.screen_size();
        let answer = match (item, action) {
            (COLORS, READ | READ_LIMIT) => format!("0;{}", sixel::REGISTERS),
            (SIZE, READ) if width * height < PIXEL_LIMIT as f64 => {
                format!("0;{width:.0};{height:.0}")
            }
            (SIZE, READ | READ_LIMIT) => format!("0;{largest};{largest}"),
            (COLORS | SIZE, _) => "2".into(),
            _ => "1".into(),
        };
        self.reply(&format!("\x1b[?{item};{answer}S"));
    }
}

/// The sequence that makes text look like `pen` again.
fn sgr(pen: &ffi::GhosttyStyle) -> String {
    let mut sequence = "\x1b[0".to_owned();
    for (flag, code) in [
        (ffi::GHOSTTY_STYLE_FLAG_BOLD, 1),
        (ffi::GHOSTTY_STYLE_FLAG_FAINT, 2),
        (ffi::GHOSTTY_STYLE_FLAG_ITALIC, 3),
        (ffi::GHOSTTY_STYLE_FLAG_BLINK, 5),
        (ffi::GHOSTTY_STYLE_FLAG_INVERSE, 7),
        (ffi::GHOSTTY_STYLE_FLAG_INVISIBLE, 8),
        (ffi::GHOSTTY_STYLE_FLAG_STRIKETHROUGH, 9),
        (ffi::GHOSTTY_STYLE_FLAG_OVERLINE, 53),
    ] {
        if pen.flags & flag != 0 {
            let _ = write!(sequence, ";{code}");
        }
    }
    // The library numbers the kinds of underline as the sequence does.
    let underline = pen.flags >> ffi::GHOSTTY_STYLE_UNDERLINE_SHIFT & 0x7;
    if underline != 0 {
        let _ = write!(sequence, ";4:{underline}");
    }
    for (code, set) in [
        (38, pen.fg_color),
        (48, pen.bg_color),
        (58, pen.underline_color),
    ] {
        // SAFETY: the tag says which union member the library wrote.
        let _ = unsafe {
            match ffi::GhosttyStyleColorTag::from(set.tag) {
                ffi::GHOSTTY_STYLE_COLOR_PALETTE => {
                    write!(sequence, ";{code};5;{}", set.value.palette)
                }
                ffi::GHOSTTY_STYLE_COLOR_RGB => {
                    write!(sequence, ";{code};{}", color(number(set.value.rgb.into())))
                }
                _ => Ok(()),
            }
        };
    }
    sequence.push('m');
    sequence
}
