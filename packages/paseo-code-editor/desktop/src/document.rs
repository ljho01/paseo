//! What one editor shows: its text, how that is laid out, and how far it is
//! scrolled. JS changes it on its own thread and asks where things are; the view
//! paints it. Positions are in logical pixels from the view's top left corner.

use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use serde::Deserialize;

use react_native_gpui::host_component::border_width;

use crate::glide::Glide;
use crate::keys::Keys;
use crate::layout::{count_rows, layout, LineLayout, Palette};
use crate::rope::{LineId, Replaced, Rope, Run};
use crate::scrollbar::{Bar, Lanes};
use crate::text::{snap_up, text_system, Face};

/// Above and below the text.
const PADDING: f32 = 16.;
/// Left of the text of each line, and right of it.
const LINE_LEFT: f32 = 6.;
const LINE_RIGHT: f32 = 2.;
/// Left and right of a line number.
const NUMBER_LEFT: f32 = 5.;
const NUMBER_RIGHT: f32 = 3.;
const GUTTER_MIN: f32 = 20.;
/// How far around the view lines count as shown, as CodeMirror has them.
const MARGIN: f64 = 1000.;
/// Layouts kept of lines that do not show.
const LAYOUTS_KEPT: usize = 4000;

/// How the editor looks. Colors are 0xAARRGGBB.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// A CSS font list.
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
    pub tab_size: usize,
    /// Whether lines are numbered.
    pub gutter: bool,
    pub wrap: bool,
    /// Whether the text can be edited, and so shows a cursor.
    pub editable: bool,
    pub colors: Colors,
    /// The color of each style that runs name. The first is the text's own.
    pub styles: Vec<u32>,
    pub marks: Vec<MarkStyle>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Colors {
    pub background: u32,
    pub gutter: u32,
    pub border: u32,
    pub selection: u32,
    pub cursor: u32,
    pub scrollbar: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selected {
    pub anchor: usize,
    pub head: usize,
    /// Which row the head is on where two meet: the first when negative.
    pub assoc: i32,
}

impl Selected {
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

/// A box behind marked text, and a line around it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct MarkStyle {
    pub background: u32,
    pub outline: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub range: Range<usize>,
    /// Which of [`Config::marks`] it looks like.
    pub style: usize,
}

/// The cursors of Vim's commands: a box over a character.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockCursor {
    pub at: usize,
    /// How much of the character's height it covers, from below.
    pub height: f32,
    pub color: u32,
}

/// Brings a range into view.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reveal {
    pub anchor: usize,
    pub head: usize,
    pub assoc: i32,
    pub x: Align,
    pub y: Align,
    pub x_margin: f32,
    pub y_margin: f32,
    /// What covers the view at its top, right, bottom and left.
    pub covered: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Align {
    Nearest,
    Start,
    End,
    Center,
}

/// What an update of the editor in JS changed.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Update {
    pub config: Option<Config>,
    /// One after the other, each in the text that those before it left.
    pub changes: Vec<(usize, usize, String)>,
    /// A line, and the units and style of each run of it and the ones after.
    pub styles: Vec<(usize, Vec<Vec<usize>>)>,
    /// Anchor, head and side of each range, the main one first.
    pub selection: Option<Vec<(usize, usize, i32)>>,
    /// Start, end and style of each.
    pub marks: Option<Vec<(usize, usize, usize)>>,
    /// None for the usual cursor.
    pub block_cursors: Option<Vec<BlockCursor>>,
    pub keys: Option<Keys>,
    pub reveal: Option<Reveal>,
    /// The view is about to get another size, which the last reveal was meant for.
    pub resizes: bool,
    /// The last input that this answers, and what an input method is composing.
    pub answer: Option<u64>,
    pub composed: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// Everything there is to know about the size of things, once the view has one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Geometry {
    pub width: f32,
    pub height: f32,
    /// With its border. 0 without line numbers.
    pub gutter: f32,
    /// What is left for the text beside scrollbars that take room.
    pub client_width: f32,
    pub client_height: f32,
    /// How far there is to scroll.
    pub scroll_width: f32,
    pub scroll_height: f64,
    pub lanes: Lanes,
}

/// What the view has for the document.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
    /// Device pixels in a logical one.
    pub scale: f32,
    /// The part of `scale` that is the window's zoom.
    pub zoom: f32,
    /// Scrollbars always show and take room, as with a mouse on macOS.
    pub classic_scrollbars: bool,
}

#[derive(Default)]
pub struct Document {
    rope: Rope,
    config: Config,
    palette: Palette,
    pub selection: Vec<Selected>,
    pub marks: Vec<Mark>,
    /// Instead of the usual cursor, when there are any.
    pub block_cursors: Vec<BlockCursor>,
    pub keys: Keys,
    pub composed: Option<Range<usize>>,
    pub answered: u64,
    /// Counts the times that the cursor moved, to start its blinking again.
    pub moves: u64,
    face: Option<Face>,
    layouts: HashMap<LineId, LineLayout>,
    size: Option<Size>,
    geometry: Geometry,
    /// The widest line shown so far. How far there is to scroll sideways depends
    /// on it, not on lines never seen.
    widest: Option<(LineId, f32)>,
    /// The width that the rows were counted for.
    wrapped: Option<f32>,
    top: f64,
    left: f32,
    reveal: Option<Reveal>,
    revealed: Option<Revealed>,
    glide: Option<Glide>,
}

/// A reveal that is done, and how far the view was scrolled before and after.
struct Revealed {
    reveal: Reveal,
    from: (f64, f32),
    to: (f64, f32),
    /// See [`Update::resizes`].
    resizes: bool,
}

impl Document {
    pub fn open(text: &str) -> Document {
        Document {
            rope: Rope::new(text),
            selection: vec![Selected::default()],
            ..Document::default()
        }
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    pub fn face(&self) -> Option<&Face> {
        self.face.as_ref()
    }

    /// How far it is scrolled, in whole device pixels.
    pub fn scroll(&self) -> (f64, f32) {
        let scale = self.face.as_ref().map_or(1., Face::scale);
        (
            (self.top * f64::from(scale)).round() / f64::from(scale),
            (self.left * scale).round() / scale,
        )
    }

    pub fn line_height(&self) -> f32 {
        self.face.as_ref().map_or(0., |face| face.line_height)
    }

    pub fn update(&mut self, update: Update) {
        if let Some(config) = update.config {
            self.configure(config);
        }
        if !update.changes.is_empty() {
            self.change(&update.changes);
        }
        for (first, lines) in update.styles {
            let count = self.rope.line_count();
            for (index, runs) in (first..count).zip(lines) {
                let run = |pair: &[usize]| Run {
                    units: pair[0],
                    style: pair[1],
                };
                self.rope
                    .set_runs(index, runs.chunks_exact(2).map(run).collect());
            }
        }
        if let Some(ranges) = update.selection {
            self.selection = ranges
                .into_iter()
                .map(|(anchor, head, assoc)| Selected {
                    anchor,
                    head,
                    assoc,
                })
                .collect();
            self.moves += 1;
        }
        if let Some(marks) = update.marks {
            self.marks = marks
                .into_iter()
                .map(|(from, to, style)| Mark {
                    range: from..to,
                    style,
                })
                .collect();
        }
        if let Some(cursors) = update.block_cursors {
            self.block_cursors = cursors;
        }
        if let Some(answer) = update.answer {
            self.answered = answer;
            self.composed = update.composed.map(|(from, to)| from..to);
        }
        if let Some(keys) = update.keys {
            self.keys = keys;
        }
        if update.reveal.is_some() {
            self.reveal = update.reveal;
        }
        self.settle();
        if let Some(revealed) = self.revealed.as_mut().filter(|_| update.resizes) {
            revealed.resizes = true;
        }
    }

    fn configure(&mut self, config: Config) {
        let before = &self.config;
        let same_text = before.font_family == config.font_family
            && before.font_size == config.font_size
            && before.line_height == config.line_height;
        if !same_text {
            self.face = None;
        }
        if !same_text || before.tab_size != config.tab_size || before.wrap != config.wrap {
            self.layouts.clear();
            self.widest = None;
            self.wrapped = None;
        }
        if before.wrap && !config.wrap {
            self.rope.set_all_rows(|_| 1);
        }
        if self.palette.id == 0 || self.palette.colors != config.styles {
            self.palette = Palette {
                id: self.palette.id + 1,
                colors: config.styles.clone(),
            };
        }
        self.config = config;
    }

    /// Changes the text. What is at the top of the view stays there when lines
    /// above it come or go, and a view scrolled to the end stays at the end.
    fn change(&mut self, changes: &[(usize, usize, String)]) {
        let at_end = self.geometry.height > 0.
            && self.top > (self.geometry.scroll_height - self.client_height() - 4.).max(1.);
        let before = self
            .rope
            .line_at_row(self.row_at(self.top + 8. + f64::from(PADDING)));
        let (mut anchor, row) = (before.start, before.row);
        let height = self.geometry.scroll_height;
        for (from, to, text) in changes {
            let (from, to) = (*from, *to);
            let inserted = crate::rope::units(text);
            if anchor > to || (anchor == to && to > from) {
                anchor = anchor - (to - from) + inserted;
            } else if anchor > from {
                anchor = from;
            }
            let replaced = self.rope.replace(from..to, text);
            self.forget(&replaced);
        }
        let moved = if at_end {
            self.content_height() - height
        } else {
            let line = self.rope.line_at(anchor);
            (line.row as f64 - row as f64) * f64::from(self.line_height())
        };
        if moved.abs() > 1. {
            self.top += moved;
        }
    }

    fn forget(&mut self, replaced: &Replaced) {
        for id in &replaced.removed {
            self.layouts.remove(id);
        }
        if let Some((id, _)) = self.widest {
            if replaced.removed.contains(&id) {
                self.widest = None;
            }
        }
        if let (Some(width), Some(face)) = (self.wrapped, &mut self.face) {
            for index in replaced.first..replaced.first + replaced.added {
                let rows = count_rows(
                    self.rope.line(index).line,
                    face,
                    self.config.tab_size,
                    width,
                );
                self.rope.set_rows(index, rows);
            }
        }
    }

    pub fn resize(&mut self, size: Size) {
        let known = self.size.replace(size);
        if known.is_some_and(|known| (known.width, known.height) != (size.width, size.height)) {
            let scroll = (self.top, self.left);
            if let Some(revealed) = self.revealed.take() {
                if revealed.resizes && revealed.to == scroll {
                    (self.top, self.left) = revealed.from;
                    self.reveal = Some(revealed.reveal);
                }
            }
        }
        self.settle();
    }

    pub fn classic_scrollbars(&self) -> bool {
        self.size.is_some_and(|size| size.classic_scrollbars)
    }

    /// Lays out what shows, and brings into view what waits for that.
    fn settle(&mut self) {
        let Some(view) = self.size else {
            return;
        };
        let Size {
            width,
            height,
            scale,
            ..
        } = view;
        if self.config.font_size <= 0. || width <= 0. || height <= 0. {
            return;
        }
        let size = self.config.font_size;
        if !self.face.as_ref().is_some_and(|face| face.is(size, scale)) {
            let Some(system) = text_system() else {
                return;
            };
            let Config {
                font_family,
                line_height,
                ..
            } = &self.config;
            self.face = Some(Face::new(system, font_family, size, *line_height, scale));
            self.layouts.clear();
            self.widest = None;
            self.wrapped = None;
        }
        self.measure(view);
        self.clamp_scroll();
        if let Some(reveal) = self.reveal.take() {
            self.glide = None;
            let from = (self.top, self.left);
            self.bring_into_view(&reveal);
            // Lines that were not shown before may be wider than those that were.
            self.measure(view);
            self.clamp_scroll();
            self.revealed = Some(Revealed {
                reveal,
                from,
                to: (self.top, self.left),
                resizes: false,
            });
        }
    }

    fn measure(&mut self, view: Size) {
        let Size { width, height, .. } = view;
        let gutter = self.gutter_width();
        // A scrollbar takes room, which may take another one to show.
        let mut lanes = Lanes::default();
        for _ in 0..3 {
            let client_width = width - lanes.vertical;
            if self.config.wrap {
                self.wrap(client_width - gutter - LINE_LEFT - LINE_RIGHT);
            }
            self.lay_out_shown(f64::from(height));
            let text = self.widest.map_or(0., |(_, width)| width);
            let scale = self.face.as_ref().map_or(1., Face::scale);
            let content = snap_up(LINE_LEFT + text + LINE_RIGHT, scale);
            let fills = client_width - gutter;
            let content = if self.config.wrap {
                fills
            } else {
                content.max(fills)
            };
            let scroll_height = self.content_height();
            self.geometry = Geometry {
                width,
                height,
                gutter,
                client_width,
                client_height: height - lanes.horizontal,
                scroll_width: gutter + content,
                scroll_height: scroll_height.max(f64::from(height - lanes.horizontal)),
                lanes,
            };
            if !view.classic_scrollbars {
                break;
            }
            let needed = Lanes::needed(
                self.geometry.scroll_width - client_width > 0.5,
                scroll_height - f64::from(height - lanes.horizontal) > 0.5,
                view.zoom,
            );
            // One that turned out to be needed stays, or this would never end.
            let needed = needed.or(lanes);
            if needed == lanes {
                break;
            }
            lanes = needed;
        }
    }

    fn gutter_width(&mut self) -> f32 {
        let lines = self.rope.line_count();
        let Some(face) = self.face.as_mut().filter(|_| self.config.gutter) else {
            return 0.;
        };
        // Room for the greatest number with as many digits as the last one has.
        let digits = lines.to_string().len() as f32 * face.width('9');
        let number = snap_up(digits, face.scale()) + NUMBER_LEFT + NUMBER_RIGHT;
        number.max(GUTTER_MIN) + border_width(1.)
    }

    fn wrap(&mut self, width: f32) {
        if self.wrapped == Some(width) {
            return;
        }
        let Some(face) = &mut self.face else {
            return;
        };
        let line_height = f64::from(face.line_height);
        let shown = self.rope.line_at_row((self.top / line_height) as usize);
        let (index, into) = (shown.index, self.top - shown.row as f64 * line_height);
        let tab_size = self.config.tab_size;
        self.rope
            .set_all_rows(|line| count_rows(line, face, tab_size, width));
        self.layouts.clear();
        self.widest = None;
        if self.wrapped.replace(width).is_some() {
            self.top = self.rope.line(index).row as f64 * line_height + into;
        }
    }

    /// Lays out the lines in and around the view.
    fn lay_out_shown(&mut self, height: f64) {
        let rows = self.row_at(self.top - MARGIN)..self.row_at(self.top + height + MARGIN) + 1;
        let Some(face) = &mut self.face else {
            return;
        };
        let (wrap, tab_size) = (self.wrapped, self.config.tab_size);
        if self.layouts.len() > LAYOUTS_KEPT {
            self.layouts.clear();
        }
        let mut miscounted = Vec::new();
        for place in self
            .rope
            .lines_from(self.rope.line_at_row(rows.start).index)
        {
            if place.row >= rows.end {
                break;
            }
            let layout = self
                .layouts
                .entry(place.line.id)
                .or_insert_with(|| layout(place.line, face, tab_size, wrap));
            if self.widest.is_none_or(|(_, width)| layout.width > width) {
                self.widest = Some((place.line.id, layout.width));
            }
            if layout.rows.len() != place.line.rows {
                miscounted.push((place.index, layout.rows.len()));
            }
        }
        let shown = self.row_at(self.top);
        let first = self.rope.line_at_row(shown).index;
        for (index, rows) in miscounted {
            let before = self.rope.line(index).line.rows;
            self.rope.set_rows(index, rows);
            if index < first {
                let line_height = f64::from(self.line_height());
                self.top += (rows as f64 - before as f64) * line_height;
            }
        }
    }

    fn content_height(&self) -> f64 {
        self.rope.row_count() as f64 * f64::from(self.line_height()) + 2. * f64::from(PADDING)
    }

    fn client_height(&self) -> f64 {
        f64::from(self.geometry.client_height)
    }

    /// The row at a distance from the top of the text and the space above it.
    fn row_at(&self, y: f64) -> usize {
        let row = (y - f64::from(PADDING)) / f64::from(self.line_height().max(1.));
        (row.max(0.) as usize).min(self.rope.row_count() - 1)
    }

    fn row_top(&self, row: usize) -> f32 {
        let row = row as f64 * f64::from(self.line_height());
        (f64::from(PADDING) + row - self.scroll().0) as f32
    }

    /// How far it can be scrolled.
    pub fn furthest_scroll(&self) -> (f64, f32) {
        let geometry = &self.geometry;
        let top = geometry.scroll_height - f64::from(geometry.client_height);
        let left = geometry.scroll_width - geometry.client_width;
        (top.max(0.), left.max(0.))
    }

    fn clamp_scroll(&mut self) {
        let (top, left) = self.furthest_scroll();
        self.top = self.top.clamp(0., top);
        self.left = self.left.clamp(0., left);
    }

    /// Scrolls on from where it is going, over a while of which [`Self::glide`] shows
    /// each moment.
    pub fn glide_by(&mut self, left: f64, top: f64, length: Duration, now: Instant) {
        let from = [self.top, f64::from(self.left)];
        let (speed, end) = match &self.glide {
            Some(glide) => (glide.speed_at(now), glide.end()),
            None => ([0., 0.], from),
        };
        let furthest = self.furthest_scroll();
        let to = [
            (end[0] + top).clamp(0., furthest.0),
            (end[1] + left).clamp(0., f64::from(furthest.1)),
        ];
        self.glide = (to != from).then(|| Glide::new(from, speed, to, now, length));
    }

    /// Returns whether it goes on.
    pub fn glide(&mut self, now: Instant) -> bool {
        let Some(glide) = self.glide.take() else {
            return false;
        };
        let [top, left] = glide.at(now);
        self.scroll_to(top, left as f32);
        if !glide.is_over(now) {
            self.glide = Some(glide);
        }
        self.glide.is_some()
    }

    /// Returns whether that moved anything.
    pub fn scroll_to(&mut self, top: f64, left: f32) -> bool {
        self.glide = None;
        let before = (self.top, self.left);
        (self.top, self.left) = (top, left);
        self.clamp_scroll();
        if (self.top, self.left) == before {
            return false;
        }
        self.settle();
        true
    }

    pub fn scroll_by(&mut self, x: f32, y: f64) -> bool {
        self.scroll_to(self.top + y, self.left + x)
    }

    pub fn bar(&self, vertical: bool) -> Option<Bar> {
        Bar::new(&self.geometry, &self.size?, self.top, self.left, vertical)
    }

    /// Where the text starts, scrolled.
    pub fn text_left(&self) -> f32 {
        self.geometry.gutter + LINE_LEFT - self.scroll().1
    }

    /// The left and right end of a selection that goes on past the rows' text.
    pub fn sides(&self) -> (f32, f32) {
        let right = self.geometry.scroll_width - self.scroll().1 - LINE_RIGHT;
        (self.text_left(), right)
    }

    /// The lines that show, with their layouts and the top of each.
    pub fn shown(&self) -> Range<usize> {
        let first = self.rope.line_at_row(self.row_at(self.top)).index;
        let end = self.top + f64::from(self.geometry.height);
        first..self.rope.line_at_row(self.row_at(end)).index + 1
    }

    /// The lines in and around the view, which JS has to have colored.
    pub fn near(&self) -> Range<usize> {
        let first = self.rope.line_at_row(self.row_at(self.top - MARGIN)).index;
        let end = self.top + f64::from(self.geometry.height) + MARGIN;
        first..self.rope.line_at_row(self.row_at(end)).index + 1
    }

    /// The offset where the last line that shows ends.
    pub fn shown_end(&self) -> usize {
        self.rope.line(self.shown().end - 1).end()
    }

    /// Where a character is, and itself in the color of plain text, with its
    /// baseline. One that does not show is as wide as a space, and a tab is its last
    /// column.
    pub fn character_at(
        &mut self,
        offset: usize,
    ) -> Option<(Rect, Option<(gpui::ShapedLine, f32)>)> {
        let at = self.coords_at(offset, 1)?;
        let place = self.rope.line_at(offset);
        let line = place.line;
        let character = line.text[line.byte(offset - place.start)..].chars().next();
        let tab = character == Some('\t');
        let shown = character.filter(|character| !character.is_control());
        let style = line.style_at(offset - place.start);
        let after = if tab {
            self.coords_at(offset + 1, -1)
        } else {
            None
        };
        let ink = self.palette.color(style);
        let face = self.face.as_mut()?;
        let left = after.map_or(at.left, |after| after.left - face.space);
        let letter = shown.map(|character| face.shape_plain(character.to_string(), ink));
        let width = letter
            .as_ref()
            .map_or(face.space, |letter| f32::from(letter.width()));
        let rect = Rect {
            left,
            right: left + snap_up(width, face.scale()),
            ..at
        };
        let baseline = at.top + face.ascent;
        Some((rect, letter.map(|letter| (letter, baseline))))
    }

    /// Calls `paint` with every row that shows, to paint its text.
    pub fn paint_rows(&mut self, mut paint: impl FnMut(PaintedRow<'_>)) {
        let shown = self.shown();
        let (left, width) = (self.text_left(), self.geometry.width);
        let tops: Vec<(usize, f32)> = self
            .rope
            .lines_from(shown.start)
            .take(shown.len())
            .map(|place| (place.index, self.row_top(place.row)))
            .collect();
        let Some(face) = &mut self.face else {
            return;
        };
        let height = self.geometry.height;
        for (index, top) in tops {
            let place = self.rope.line(index);
            let Some(layout) = self.layouts.get_mut(&place.line.id) else {
                continue;
            };
            for (row, laid_out) in layout.rows.iter_mut().enumerate() {
                let top = top + row as f32 * face.line_height;
                if top + face.line_height < 0. || top > height {
                    continue;
                }
                let baseline = top + face.leading + face.ascent;
                let visible = -left..width - left;
                laid_out.paint(place.line, visible, face, &self.palette, |line, x| {
                    paint(PaintedRow {
                        line,
                        x: left + x,
                        baseline,
                    });
                });
            }
        }
    }

    /// The numbers of the lines that show, and the baseline of each.
    pub fn numbers(&self) -> Vec<(usize, f32)> {
        let Some(face) = &self.face else {
            return Vec::new();
        };
        let shown = self.shown();
        self.rope
            .lines_from(shown.start)
            .take(shown.len())
            .map(|place| {
                let top = self.row_top(place.row);
                (place.index + 1, top + face.leading + face.ascent)
            })
            .collect()
    }

    pub fn number(&mut self, number: usize, color: u32) -> Option<(gpui::ShapedLine, f32)> {
        let gutter = self.geometry.gutter;
        let face = self.face.as_mut()?;
        let line = face.shape_plain(number.to_string(), color);
        let x = gutter - border_width(1.) - NUMBER_RIGHT - f32::from(line.width());
        Some((line, x))
    }

    fn layout_of(&mut self, index: usize) -> Option<&LineLayout> {
        let face = self.face.as_mut()?;
        let line = self.rope.line(index).line;
        let (wrap, tab_size) = (self.wrapped, self.config.tab_size);
        Some(
            self.layouts
                .entry(line.id)
                .or_insert_with(|| layout(line, face, tab_size, wrap)),
        )
    }

    /// Where the text at an offset is, as high as the text, not the line.
    pub fn coords_at(&mut self, offset: usize, side: i32) -> Option<Rect> {
        let place = self.rope.line_at(offset);
        let (index, first_row, unit) = (
            place.index,
            place.row,
            offset.min(place.end()) - place.start,
        );
        let (row, x) = {
            self.layout_of(index)?;
            let line = self.rope.line(index).line;
            let layout = self.layouts.get(&line.id)?;
            let row = layout.row_of(unit, side);
            (row, layout.rows[row].x(line, unit, side))
        };
        let left = self.text_left() + x;
        let face = self.face.as_ref()?;
        let top = self.row_top(first_row + row) + face.leading;
        Some(Rect {
            left,
            top,
            right: left,
            bottom: top + face.text_height,
        })
    }

    /// The offset closest to a point, and which side of it the point is on.
    pub fn offset_at(&mut self, x: f32, y: f32) -> Option<(usize, i32)> {
        let line_height = f64::from(self.face.as_ref()?.line_height);
        let y = f64::from(y) + self.scroll().0 - f64::from(PADDING);
        if y < 0. {
            return Some((0, 1));
        }
        if y > self.rope.row_count() as f64 * line_height {
            return Some((self.rope.len(), -1));
        }
        let row = ((y / line_height) as usize).min(self.rope.row_count() - 1);
        let place = self.rope.line_at_row(row);
        let (index, start, row) = (place.index, place.start, row - place.row);
        let left = self.text_left();
        self.layout_of(index)?;
        let line = self.rope.line(index).line;
        let layout = self.layouts.get(&line.id)?;
        let laid_out = &layout.rows[row.min(layout.rows.len() - 1)];
        let (unit, before) = laid_out.unit_at(line, x - left);
        Some((start + unit, if before { -1 } else { 1 }))
    }

    /// The offsets where the row that shows an offset starts and ends.
    pub fn row_around(&mut self, offset: usize, side: i32) -> Option<Range<usize>> {
        let place = self.rope.line_at(offset);
        let (index, start) = (place.index, place.start);
        let unit = offset.min(place.end()) - start;
        let layout = self.layout_of(index)?;
        let row = &layout.rows[layout.row_of(unit, side)];
        Some(start + row.units.start..start + row.units.end)
    }

    /// The rectangles behind a selected range, those of CodeMirror's
    /// `drawSelection`: as high as the text in the first and the last row, and all
    /// of the rows between them.
    pub fn rectangles(&mut self, range: Range<usize>) -> Vec<Rect> {
        self.try_rectangles(range).unwrap_or_default()
    }

    fn try_rectangles(&mut self, range: Range<usize>) -> Option<Vec<Rect>> {
        let shown = self.shown();
        let (first, last) = (
            self.rope.line(shown.start).start,
            self.rope.line(shown.end - 1),
        );
        if range.is_empty() || range.end < first || range.start > last.end() {
            return Some(Vec::new());
        }
        // A row above the view and one below, so that no end shows that is not one.
        let first = self.rope.line(shown.start.saturating_sub(2)).start;
        let end = self
            .rope
            .line((shown.end + 1).min(self.rope.line_count() - 1))
            .end();
        let range = range.start.max(first)..range.end.min(end);

        let (left, right) = self.sides();
        let top_row = self.row_around(range.start, 1)?;
        let bottom_row = self.row_around(range.end, -1)?;
        if top_row == bottom_row {
            return self.parts_of_row(range);
        }
        let mut top = self.parts_of_row(range.start..top_row.end)?;
        let mut bottom = self.parts_of_row(bottom_row.start..range.end)?;
        // Only what comes last in its row reaches the side, which text from right to left
        // does not.
        let end = self.coords_at(top_row.end, -1)?.left;
        if let Some(last) = top.last_mut().filter(|last| last.right == end) {
            last.right = right;
        }
        let start = self.coords_at(bottom_row.start, 1)?.left;
        if let Some(first) = bottom.first_mut().filter(|first| first.left == start) {
            first.left = left;
        }
        let (above, below) = (top.first()?.bottom, bottom.first()?.top);
        let mut rectangles = Vec::new();
        if top_row.end + 1 < bottom_row.start {
            rectangles.push(Rect {
                left,
                top: above,
                right,
                bottom: below,
            });
        } else if above < below {
            let middle = (above + below) / 2.;
            top.iter_mut().for_each(|part| part.bottom = middle);
            bottom.iter_mut().for_each(|part| part.top = middle);
        }
        rectangles.append(&mut top);
        rectangles.append(&mut bottom);
        Some(rectangles)
    }

    /// Where a row shows some of its offsets: more than one part if text runs both ways.
    fn parts_of_row(&mut self, range: Range<usize>) -> Option<Vec<Rect>> {
        let from = self.coords_at(range.start, 1)?;
        let text_left = self.text_left();
        let place = self.rope.line_at(range.start);
        let units = range.start - place.start..range.end - place.start;
        let layout = self.layouts.get(&place.line.id)?;
        let row = &layout.rows[layout.row_of(units.start, 1)];
        let part = |part: Range<f32>| Rect {
            left: text_left + part.start,
            right: text_left + part.end,
            ..from
        };
        Some(row.parts(place.line, units).into_iter().map(part).collect())
    }

    /// The rectangles behind a selected range where the browser draws them, in text
    /// that cannot be edited: as high as each row and as wide as its text, with a
    /// space for the line break.
    pub fn text_rectangles(&mut self, range: Range<usize>) -> Vec<Rect> {
        let Some((leading, line_height, space)) = self
            .face
            .as_ref()
            .map(|face| (face.leading, face.line_height, face.space))
        else {
            return Vec::new();
        };
        let shown = self.shown();
        let first = self.rope.line(shown.start).start;
        let last = self.rope.line(shown.end - 1).end();
        let mut at = range.start.max(first);
        let mut rectangles = Vec::new();
        while at < range.end && at <= last {
            let Some(row) = self.row_around(at, 1) else {
                break;
            };
            let to = range.end.min(row.end);
            let line_end = self.rope.line_at(at).end();
            let breaks = to == line_end && to < range.end;
            let mut parts = self.parts_of_row(at..to).unwrap_or_default();
            if let Some(last) = parts.last_mut().filter(|_| breaks) {
                last.right += space;
            }
            rectangles.extend(parts.into_iter().map(|part| Rect {
                top: part.top - leading,
                bottom: part.top - leading + line_height,
                ..part
            }));
            at = if to == line_end {
                to + 1
            } else {
                to.max(at + 1)
            };
        }
        rectangles
    }

    /// The parts of the rows that show a marked range.
    pub fn spans(&mut self, range: &Range<usize>) -> Vec<Rect> {
        let shown = self.shown();
        let first = self.rope.line(shown.start).start;
        let end = self.rope.line(shown.end - 1).end();
        let (mut at, end) = (range.start.max(first), range.end.min(end));
        let mut spans = Vec::new();
        while at < end {
            let Some(row) = self.row_around(at, 1) else {
                break;
            };
            let to = end.min(row.end);
            if at < to {
                spans.extend(self.parts_of_row(at..to).unwrap_or_default());
            }
            // The next row of the line, or the next line.
            let line_end = self.rope.line_at(at).end();
            at = if to == line_end {
                to + 1
            } else {
                to.max(at + 1)
            };
        }
        spans
    }

    /// Scrolls as CodeMirror's `scrollRectIntoView` does.
    fn bring_into_view(&mut self, reveal: &Reveal) {
        let empty = reveal.anchor == reveal.head;
        let side = match reveal.assoc {
            0 if empty => 0,
            0 if reveal.head > reveal.anchor => -1,
            0 => 1,
            assoc => assoc,
        };
        let Some(mut rect) = self.coords_at(reveal.head, side) else {
            return;
        };
        if !empty {
            let side = if reveal.anchor > reveal.head { -1 } else { 1 };
            if let Some(other) = self.coords_at(reveal.anchor, side) {
                rect = Rect {
                    left: rect.left.min(other.left),
                    top: rect.top.min(other.top),
                    right: rect.right.max(other.right),
                    bottom: rect.bottom.max(other.bottom),
                };
            }
        }
        let [top, right, bottom, left] = reveal.covered;
        // CodeMirror reads the width of its gutters with `offsetWidth`, in whole points.
        let rect = Rect {
            left: rect.left - left.max(self.geometry.gutter.round()),
            top: rect.top - top,
            right: rect.right + right,
            bottom: rect.bottom + bottom,
        };
        let after = reveal.head >= reveal.anchor;
        let Geometry {
            width,
            height,
            client_width,
            client_height,
            ..
        } = self.geometry;
        let x_margin = reveal.x_margin.clamp(-width, width);
        let y_margin = reveal.y_margin.clamp(-height, height);
        let y = distance(
            rect.top,
            rect.bottom,
            client_height,
            y_margin,
            reveal.y,
            after,
        );
        let x = distance(
            rect.left,
            rect.right,
            client_width,
            x_margin,
            reveal.x,
            after,
        );
        self.top += f64::from(y);
        self.left += x;
    }
}

/// How far to scroll for `start..end` to be where it is wanted in a view of a
/// length. `after` says to prefer the end when both do not fit.
fn distance(start: f32, end: f32, length: f32, margin: f32, align: Align, after: bool) -> f32 {
    match align {
        Align::Nearest if start < margin => {
            let up = start - margin;
            if after && end > length + up {
                end - length + margin
            } else {
                up
            }
        }
        Align::Nearest if end > length - margin => {
            let down = end - length + margin;
            if !after && start - down < 0. {
                start - margin
            } else {
                down
            }
        }
        Align::Nearest => 0.,
        Align::Center if end - start <= length => (start + end) / 2. - length / 2.,
        Align::Start => start - margin,
        Align::Center if !after => start - margin,
        Align::Center | Align::End => end - length + margin,
    }
}

pub struct PaintedRow<'a> {
    pub line: &'a gpui::ShapedLine,
    pub x: f32,
    pub baseline: f32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::set_text_system;
    use gpui::TestAppContext;

    const ROW: f32 = 18.;

    fn open(text: &str, wrap: bool, cx: &TestAppContext) -> Document {
        set_text_system(cx.text_system().clone());
        let mut document = Document::open(text);
        document.update(Update {
            config: Some(Config {
                font_family: "monospace".to_string(),
                font_size: 12.,
                line_height: ROW,
                tab_size: 2,
                gutter: true,
                wrap,
                editable: true,
                ..Config::default()
            }),
            ..Update::default()
        });
        document.resize(Size {
            width: 200.,
            height: 200.,
            scale: 2.,
            zoom: 1.,
            classic_scrollbars: false,
        });
        document
    }

    fn lines(count: usize) -> String {
        let lines: Vec<String> = (0..count).map(|line| format!("line {line}")).collect();
        lines.join("\n")
    }

    fn reveal(document: &mut Document, at: usize, y: Align) -> Rect {
        document.update(Update {
            reveal: Some(Reveal {
                anchor: at,
                head: at,
                assoc: 0,
                x: Align::Nearest,
                y,
                x_margin: 5.,
                y_margin: 5.,
                covered: [0.; 4],
            }),
            ..Update::default()
        });
        document.coords_at(at, 1).unwrap()
    }

    #[gpui::test]
    fn what_shows_stays_when_the_text_above_it_changes(cx: &mut TestAppContext) {
        let mut document = open(&lines(200), false, cx);
        document.scroll_to(1000., 0.);
        let shown = document.offset_at(100., 100.).unwrap().0;

        document.update(Update {
            changes: vec![(0, 0, "two\nmore\n".to_string())],
            ..Update::default()
        });

        assert_eq!(document.scroll().0, 1000. + 2. * f64::from(ROW));
        assert_eq!(document.offset_at(100., 100.).unwrap().0, shown + 9);
    }

    #[gpui::test]
    fn a_selection_fills_the_rows_between_its_ends(cx: &mut TestAppContext) {
        let mut document = open("one\ntwo\nthree\nfour", false, cx);
        let (left, right) = document.sides();
        let from = document.coords_at(1, 1).unwrap();
        let to = document.coords_at(16, -1).unwrap();

        let [middle, top, bottom] = document.rectangles(1..16)[..] else {
            panic!("three rectangles");
        };

        assert_eq!(top, Rect { right, ..from });
        assert_eq!(bottom, Rect { left, ..to });
        assert_eq!((middle.left, middle.right), (left, right));
        assert_eq!((middle.top, middle.bottom), (top.bottom, bottom.top));
        assert_eq!(document.rectangles(1..3).len(), 1);
        assert!(document.rectangles(2..2).is_empty());
    }

    #[gpui::test]
    fn a_selection_covers_only_text_that_cannot_be_edited(cx: &mut TestAppContext) {
        let mut document = open("one\n\nthree\nfour", false, cx);
        let (space, row) = (document.face().unwrap().space, document.line_height());
        let left = document.text_left();
        let end = document.coords_at(3, -1).unwrap().left;

        let rectangles = document.text_rectangles(1..7);

        assert_eq!(rectangles.len(), 3);
        assert_eq!(rectangles[0].right, end + space);
        assert_eq!(
            (rectangles[1].left, rectangles[1].right),
            (left, left + space)
        );
        assert_eq!(rectangles[2].right, document.coords_at(7, -1).unwrap().left);
        for pair in rectangles.windows(2) {
            assert!((pair[1].top - pair[0].top - row).abs() < 0.01);
            assert!((pair[1].top - pair[0].bottom).abs() < 0.01);
        }
    }

    #[gpui::test]
    fn a_cursor_is_brought_into_view(cx: &mut TestAppContext) {
        let text = lines(200);
        let mut document = open(&text, false, cx);

        let end = reveal(&mut document, text.len(), Align::Nearest);
        assert_eq!(end.bottom, 200. - 5.);

        let start = reveal(&mut document, 0, Align::Nearest);
        assert_eq!(start.top, 5.);

        let middle = reveal(&mut document, text.len() / 2, Align::Center);
        assert!(((middle.top + middle.bottom) / 2. - 100.).abs() < 0.5);
    }

    #[gpui::test]
    fn the_start_of_a_line_is_shown_beside_a_gutter_of_whole_points(cx: &mut TestAppContext) {
        let long = "long ".repeat(60);
        let mut document = open(&format!("{long}\n{}", lines(120)), false, cx);
        document.update(Update {
            config: Some(Config {
                gutter: true,
                ..document.config.clone()
            }),
            ..Update::default()
        });
        let gutter = document.geometry().gutter;
        assert_ne!(gutter, gutter.round());
        reveal(&mut document, long.len(), Align::Nearest);
        reveal(&mut document, 0, Align::Nearest);
        // The padding of the line, less the margin.
        let expected = gutter - gutter.round() + LINE_LEFT - 5.;
        assert!((document.scroll().1 - expected).abs() <= 0.25);
    }

    #[gpui::test]
    fn a_glide_adds_up_and_ends_where_the_text_does(cx: &mut TestAppContext) {
        let mut document = open(&lines(200), false, cx);
        let (start, length) = (Instant::now(), Duration::from_millis(100));
        let halfway = start + length / 2;

        document.glide_by(0., 40., length, start);
        assert!(document.glide(halfway));
        assert!((document.scroll().0 - 20.).abs() < 0.01);
        document.glide_by(0., 40., length, halfway);
        assert!(!document.glide(halfway + length));
        assert_eq!(document.scroll().0, 80.);

        document.glide_by(0., 1e9, length, start);
        document.glide(start + length);
        let deepest = document.geometry().scroll_height - 200.;
        assert_eq!(document.scroll().0, deepest);

        document.glide_by(0., -40., length, start);
        document.scroll_to(100., 0.);
        assert!(!document.glide(start + length));
        assert_eq!(document.scroll().0, 100.);
    }

    #[gpui::test]
    fn a_reveal_is_for_the_size_that_the_view_gets(cx: &mut TestAppContext) {
        let text = lines(200);
        let mut document = open(&text, false, cx);
        let taller = Size {
            height: 260.,
            ..document.size.unwrap()
        };
        reveal(&mut document, text.len() / 2, Align::Center);
        document.update(Update {
            resizes: true,
            ..Update::default()
        });

        document.resize(taller);
        let place = document.coords_at(text.len() / 2, 1).unwrap();
        assert!(((place.top + place.bottom) / 2. - 130.).abs() < 0.5);

        let scroll = document.scroll();
        document.resize(Size {
            height: 200.,
            ..taller
        });
        assert_eq!(document.scroll(), scroll);
    }

    #[gpui::test]
    fn every_place_of_a_wrapped_line_is_found_where_it_shows(cx: &mut TestAppContext) {
        let text = "some words that do not all fit in a row, 그리고 한국어 문장";
        let mut document = open(text, true, cx);
        let length = document.rope().len();
        let first = document.row_around(0, 1).unwrap();
        assert!(first.end < length);

        let ends = document.coords_at(first.end, -1).unwrap();
        let starts = document.coords_at(first.end, 1).unwrap();
        assert_eq!(starts.top - ends.top, ROW);
        assert_eq!(starts.left, document.text_left());

        for offset in 0..length {
            let place = document.coords_at(offset, 1).unwrap();
            let found = document.offset_at(place.left + 0.1, place.top + 1.);
            assert_eq!(found, Some((offset, 1)), "at {offset}");
        }
    }
}
