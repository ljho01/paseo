//! Turns a [`Screen`] into pixels: [`Painter::prepare`] lays out the rows that
//! changed, and [`Prepared::paint`] draws them.

mod draw;
mod images;
mod metrics;
mod overlay;
mod preedit;
mod row;
mod sprites;

use std::rc::Rc;
use std::sync::Arc;

use gpui::{RenderImage, Window};
use paseo_ghostty_vt::{Cursor, CursorPosition, CursorStyle, Rgb};

pub use metrics::{FontSpec, Metrics};

use crate::screen::{Highlight, Row, Screen};
use row::{RowLayout, RowShaper, Selected};
use sprites::Sprites;

/// Keeps the layouts of the rows it has painted.
#[derive(Default)]
pub struct Painter {
    font: FontSpec,
    metrics: Option<Rc<Metrics>>,
    sprites: Rc<Sprites>,
    /// By line. A layout holds for as long as its row is the same allocation.
    rows: Vec<LaidOut>,
    /// The terminal's background when `rows` were laid out: inverse and faint
    /// text take their color from it.
    background: Option<Rgb>,
    highlight: Highlight,
    /// The pictures drawn last.
    pictures: Vec<Arc<RenderImage>>,
}

#[derive(Clone)]
struct LaidOut {
    row: Arc<Row>,
    layout: Rc<RowLayout>,
    /// The row in the selected text's color, laid out once it is first selected.
    selected: Option<Rc<RowLayout>>,
}

/// One frame, ready to draw.
#[derive(Clone)]
pub struct Prepared {
    screen: Arc<Screen>,
    metrics: Rc<Metrics>,
    sprites: Rc<Sprites>,
    rows: Vec<LaidOut>,
}

/// The cursor to draw, and whether it blinks meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorMark {
    pub style: CursorStyle,
    pub position: CursorPosition,
    pub blinks: bool,
}

/// `None` when there is no cursor to draw.
pub fn cursor_mark(cursor: &Cursor, focused: bool) -> Option<CursorMark> {
    let position = cursor.position.filter(|_| cursor.visible)?;
    // Without the keyboard it is an outline that holds still.
    let (style, blinks) = if focused {
        (cursor.style, cursor.blinking)
    } else {
        (CursorStyle::HollowBlock, false)
    };
    Some(CursorMark {
        style,
        position,
        blinks,
    })
}

/// The 0xAARRGGBB `color` over an opaque one.
fn over(color: u32, below: Rgb) -> Rgb {
    let [alpha, r, g, b] = color.to_be_bytes().map(u32::from);
    let mix = |over: u32, below: u8| {
        ((over * alpha + u32::from(below) * (255 - alpha) + 127) / 255) as u8
    };
    Rgb {
        r: mix(r, below.r),
        g: mix(g, below.g),
        b: mix(b, below.b),
    }
}

impl Prepared {
    pub fn cursor(&self) -> Cursor {
        self.screen.cursor
    }

    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// Whether the frame is of `screen`.
    pub fn shows(&self, screen: &Arc<Screen>) -> bool {
        Arc::ptr_eq(&self.screen, screen)
    }

    pub fn has_selection(&self) -> bool {
        self.screen.viewport.has_selection
    }
}

impl Painter {
    pub fn set_font(&mut self, font: FontSpec) -> bool {
        if self.font == font {
            return false;
        }
        self.font = font;
        self.metrics = None;
        true
    }

    /// The cell the font has on `window`.
    pub fn metrics(&mut self, window: &Window) -> Rc<Metrics> {
        let scale = window.scale_factor();
        match &self.metrics {
            Some(metrics) if metrics.scale == scale => metrics.clone(),
            _ => {
                self.rows.clear();
                let text_system = window.text_system();
                let metrics = Rc::new(Metrics::measure(&self.font, scale, text_system));
                self.sprites = Rc::new(Sprites::new(metrics.cell()));
                self.metrics.insert(metrics).clone()
            }
        }
    }

    /// Notes that `pictures` are drawn from now on. Returns those that no longer
    /// are, for the caller to take off the graphics card.
    pub fn take_unused_pictures<'a>(
        &mut self,
        pictures: impl IntoIterator<Item = &'a Arc<RenderImage>>,
    ) -> Vec<Arc<RenderImage>> {
        let mut unused = std::mem::take(&mut self.pictures);
        for picture in pictures {
            unused.retain(|old| old != picture);
            if !self.pictures.contains(picture) {
                self.pictures.push(picture.clone());
            }
        }
        unused
    }

    pub fn prepare(&mut self, screen: &Arc<Screen>, window: &Window) -> Prepared {
        let metrics = self.metrics(window);
        let text_system = window.text_system();
        let highlight = screen.viewport.highlight;
        if self.background != Some(screen.background) || self.highlight != highlight {
            self.rows.clear();
            self.background = Some(screen.background);
            self.highlight = highlight;
        }

        let shaper = RowShaper {
            metrics: &metrics,
            text_system,
            default_background: screen.background,
            selected: None,
        };
        let selected = highlight.foreground.map(|text| RowShaper {
            selected: Some(Selected {
                text,
                background: over(highlight.background, screen.background),
            }),
            ..shaper
        });
        let previous = std::mem::take(&mut self.rows);
        self.rows = screen
            .rows
            .iter()
            .zip(&screen.selected)
            .enumerate()
            .map(|(line, (row, columns))| {
                let same = |cached: &&LaidOut| Arc::ptr_eq(&cached.row, row);
                // In place unless the screen scrolled.
                let cached = previous
                    .get(line)
                    .filter(same)
                    .or_else(|| previous.iter().find(same));
                let mut laid_out = match cached {
                    Some(cached) => cached.clone(),
                    None => LaidOut {
                        row: row.clone(),
                        layout: Rc::new(shaper.layout(row)),
                        selected: None,
                    },
                };
                if let (Some(_), Some(selected), None) = (columns, &selected, &laid_out.selected) {
                    laid_out.selected = Some(Rc::new(selected.layout(row)));
                }
                laid_out
            })
            .collect();

        Prepared {
            screen: screen.clone(),
            metrics,
            sprites: self.sprites.clone(),
            rows: self.rows.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
