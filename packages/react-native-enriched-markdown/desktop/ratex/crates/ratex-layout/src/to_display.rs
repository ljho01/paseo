//! Turns the tree of boxes into a flat list of what to draw.
//!
//! This is the part of a browser that KaTeX's style sheet needs: where each box ends up in its
//! line or column.

use std::sync::Arc;

use ratex_font::FontId;
use ratex_types::{Color, PathCommand};

use crate::engine::{Formula, Part};
use crate::katex_svg::{Fit, SvgWidth};
use crate::layout_box::{
    border, does_box_surround, Align, BoxContent, FallbackText, Flags, Graphic, LapSide, LayoutBox,
    LineBox, Run, LINE_HEIGHT,
};
use crate::units::{length, part, sheet_length, text_size, text_width};
use crate::Page;

/// A formula ready to be drawn. All lengths are in physical pixels, and y points down.
#[derive(Debug, Clone, Default)]
pub struct DisplayList {
    /// There is more than one line only after a `\\` or `\newline` outside of an environment.
    pub lines: Vec<DisplayLine>,
    /// The `\tag` or the numbers of the equations, for the right edge of the page.
    pub tag: Option<Tag>,
    pub items: Vec<DisplayItem>,
    /// Each text with the line it is in, which is what a browser highlights of it.
    pub texts: Vec<Rect>,
}

#[derive(Debug, Clone, Default)]
pub struct DisplayLine {
    /// Where the baseline is, down from that of the first line.
    pub baseline: f32,
    pub above: f32,
    pub below: f32,
    /// Outside of display mode a line may break between two of them.
    pub bases: Vec<Base>,
}

/// A part of a formula that stays in one line. Its items start at the left of the baseline.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Base {
    pub width: f32,
    /// Where the last of it ends, which can be further to the right.
    pub right: f32,
    /// How far it reaches above and below the baseline.
    pub above: f32,
    pub below: f32,
    /// Its parts of the lists.
    pub items: std::ops::Range<usize>,
    pub texts: std::ops::Range<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct Tag {
    /// Down from that of the first line.
    pub baseline: f32,
    pub base: Base,
}

/// Something to draw. The color None is that of the text around the formula.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayItem {
    pub color: Option<Color>,
    pub shape: Shape,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// A glyph with its origin at x and y.
    Glyph {
        x: f32,
        y: f32,
        /// How far the top of its line is above y. Chrome moves that to a whole pixel.
        rise: f32,
        size: f32,
        font: FontId,
        id: u16,
        character: char,
        /// `\pmb` draws it a second time.
        is_shadow: bool,
    },
    /// Characters the font lacks.
    Text {
        x: f32,
        y: f32,
        rise: f32,
        size: f32,
        text: FallbackText,
        is_shadow: bool,
    },
    /// A horizontal line that stands on y.
    Line {
        x: f32,
        y: f32,
        width: f32,
        thickness: f32,
        is_dashed: bool,
    },
    /// A vertical line that ends at x to the right.
    Separator {
        x: f32,
        top: f32,
        height: f32,
        thickness: f32,
        is_dashed: bool,
    },
    Rule(Rect),
    Frame {
        rect: Rect,
        background: Option<Color>,
        /// The width of the border, which is inside of `rect`.
        border: f32,
        /// Whether it only has a border above and to the right.
        is_angle: bool,
    },
    /// The strokes of `\cancel` from corner to corner.
    Strokes {
        rect: Rect,
        thickness: f32,
        rises: bool,
        falls: bool,
    },
    Image {
        /// The path is cut off at its edges.
        rect: Rect,
        path: Arc<[PathCommand]>,
        view_box: [f32; 2],
        fit: Fit,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Fit {
    fn align(self) -> Align {
        match self {
            Self::Stretch => Align::Left,
            Self::Slice(align) | Self::Meet(align) => align,
        }
    }

    /// The scale and the position of an image in a room, as x and y each.
    pub fn place(self, view_box: [f32; 2], room: Rect) -> ([f32; 2], [f32; 2]) {
        let scale = [room.width / view_box[0], room.height / view_box[1]];
        let (scale, align) = match self {
            Self::Stretch => return (scale, [room.x, room.y]),
            Self::Slice(align) => (scale[0].max(scale[1]), align),
            Self::Meet(align) => (scale[0].min(scale[1]), align),
        };
        let part = match align {
            Align::Left => 0.0,
            Align::Center => 0.5,
            Align::Right => 1.0,
        };
        // Some images are 400 em wide.
        let free = |room: f32, size: f32| f64::from(room) - f64::from(size) * f64::from(scale);
        let x = f64::from(room.x) + free(room.width, view_box[0]) * part;
        // Those that are cut off reach the bottom.
        let y = f64::from(room.y) + free(room.height, view_box[1]).max(0.0) * part;
        ([scale; 2], [x as f32, y as f32])
    }
}

impl Align {
    fn offset(self, room: f64) -> f64 {
        match self {
            Self::Left => 0.0,
            Self::Center => part(room, 0.5),
            Self::Right => room,
        }
    }
}

/// The offset of the shadow that makes `\pmb` look bold.
const SHADOW_OFFSET: [f64; 2] = [0.02, 0.01];

/// The width of the lines of `\cancel`.
const STROKE_WIDTH: f64 = 0.046;

/// The width of the column that gives a list its depth, in pixels.
const DEPTH_COLUMN: f64 = 2.0;

/// From the middle of a vertical arrow to its labels.
const CD_LABEL_GAP: f64 = 0.3;

pub fn to_display_list(formula: Formula, is_display: bool, page: &Page) -> DisplayList {
    let mut painter = Painter {
        page,
        items: Vec::new(),
        texts: Vec::new(),
        right: 0.0,
    };
    let place = Place {
        x: 0.0,
        y: 0.0,
        line_top: 0.0,
        block_top: 0.0,
        line: [0.0; 2],
        font: page.font(),
        line_height: LINE_HEIGHT,
        width: 0.0,
        color: None,
        align: if is_display {
            Align::Center
        } else {
            Align::Left
        },
        shadow: None,
    };
    // The space above each line, its size and its parts.
    let mut lines = vec![(0.0, LineBox::default(), Vec::new())];
    for part in &formula.parts {
        match part {
            Part::NewLine(space) => lines.push((*space, LineBox::default(), Vec::new())),
            Part::Base(base) => {
                let (line, base) = painter.base(base, &place);
                if let Some((_, size, bases)) = lines.last_mut() {
                    size.cover(LineBox::root(page));
                    size.cover(line);
                    bases.push(base);
                }
            }
        }
    }
    let first_baseline = lines[0].1.above;
    let mut top = -first_baseline;
    let mut last_top = top;
    let lines = lines.into_iter().map(|(space, size, bases)| {
        last_top = top + space;
        top = last_top + size.above + size.below;
        DisplayLine {
            baseline: (last_top + size.above) as f32,
            above: size.above as f32,
            below: size.below as f32,
            bases,
        }
    });
    let lines = lines.collect();
    let tag = formula.tag.map(|tag| {
        let (line, base) = painter.base(&tag, &place);
        // It is out of the flow, where the last line starts.
        let baseline = (last_top + line.above) as f32;
        Tag { baseline, base }
    });
    let mut items = painter.items;
    items.shrink_to_fit();
    let mut texts = painter.texts;
    texts.shrink_to_fit();
    DisplayList {
        lines,
        tag,
        items,
        texts,
    }
}

/// Where a box goes, and what it takes over from what is around it.
#[derive(Clone, Copy)]
struct Place {
    x: f64,
    /// The baseline.
    y: f64,
    /// The top of the line or, in elements with a box of their own, of the text.
    line_top: f64,
    /// The top of the line, whatever is around it there.
    block_top: f64,
    /// The top and the bottom of the line, wherever in it the style sheet moves elements.
    line: [f64; 2],
    /// The font size.
    font: f64,
    /// In em.
    line_height: f64,
    /// The room in the column, for what is as wide as that.
    width: f64,
    color: Option<Color>,
    align: Align,
    shadow: Option<[f64; 2]>,
}

struct Painter<'a> {
    page: &'a Page<'a>,
    items: Vec<DisplayItem>,
    texts: Vec<Rect>,
    /// Where the last of the part ends so far.
    right: f64,
}

impl Painter<'_> {
    fn base(&mut self, base: &LayoutBox, place: &Place) -> (LineBox, Base) {
        let (start, first_text) = (self.items.len(), self.texts.len());
        let mut line = base.line(place.font, place.line_height, self.page);
        // It begins with a strut of its height and depth, but for the numbers of an environment.
        if !base.flags.contains(Flags::TAG) {
            line.add_strut(base.height, base.depth, place.font);
        }
        let place = Place {
            line_top: -line.above,
            line: [-line.above, line.below],
            ..*place
        };
        self.right = 0.0;
        self.paint_line(base, &place);
        let width = base.block_width(place.font, self.page);
        let base = Base {
            width: width as f32,
            right: width.max(self.right) as f32,
            above: line.above as f32,
            below: line.below as f32,
            items: start..self.items.len(),
            texts: first_text..self.texts.len(),
        };
        (line, base)
    }

    fn push(&mut self, color: Option<Color>, shape: Shape) {
        if color.is_none_or(|color| color.a > 0) {
            self.items.push(DisplayItem { color, shape });
        }
    }

    /// Notes a text that has a width. One that is not drawn is highlighted as well.
    fn text(&mut self, x: f64, width: f64, [top, bottom]: [f64; 2]) {
        if width > 0.0 {
            self.texts.push(Rect {
                x: x as f32,
                y: top as f32,
                width: width as f32,
                height: (bottom - top) as f32,
            });
        }
    }

    /// Paints an element in a line.
    fn paint(&mut self, node: &LayoutBox, around: &Place) {
        self.paint_at(node, around, false);
    }

    /// Paints an element that makes a line of its own.
    fn paint_line(&mut self, node: &LayoutBox, around: &Place) {
        self.paint_at(node, around, true);
    }

    fn paint_at(&mut self, node: &LayoutBox, around: &Place, is_line: bool) {
        let page = self.page;
        let font = node.font(around.font);
        let [dx, dy] = node.offset.map(|offset| length(offset, font));
        let y = around.y + dy;
        let line_height = node.line_height(around.line_height);
        let align = node.align.unwrap_or(around.align);
        let missing = if is_line {
            align.offset(node.missing_width(font, page))
        } else {
            0.0
        };
        let sides = length(node.margin[0], font) + sheet_length(node.padding[0], font);
        let place = Place {
            x: around.x + sides + missing + dx,
            y,
            line_top: if is_line {
                around.line_top + dy
            } else if node.has_box(font, line_height) {
                // Its text goes by the ascent of its font, which is in whole pixels.
                y
            } else {
                around.line_top
            },
            block_top: dy
                + if is_line {
                    around.line_top
                } else {
                    around.block_top
                },
            line: if is_line {
                around.line.map(|edge| edge + dy)
            } else {
                around.line
            },
            font,
            line_height,
            color: node.color.or(around.color),
            align,
            shadow: if node.flags.contains(Flags::TEXT_SHADOW) {
                Some(SHADOW_OFFSET.map(|offset| offset * font))
            } else {
                around.shadow
            },
            ..*around
        };
        match &node.content {
            BoxContent::Empty | BoxContent::Space(_) | BoxContent::NewLine(_) => {}
            BoxContent::Fragment(children) if is_line => {
                let mut place = place;
                for child in children {
                    let line = child.line(font, line_height, page);
                    place.line_top = place.y - line.above;
                    place.line = [place.line_top, place.y + line.below];
                    self.paint_line(child, &place);
                    place.x += child.block_width(font, page);
                }
            }
            BoxContent::Span(children) | BoxContent::Fragment(children) => {
                self.row(children, &place)
            }
            BoxContent::Symbol(symbol) => {
                let mut x = place.x;
                for run in symbol.runs() {
                    let advance = symbol.run_advance(run, font, page);
                    let shape = |[dx, dy]: [f64; 2], is_shadow: bool| {
                        let (x, y) = ((x + dx) as f32, (place.y + dy) as f32);
                        let rise = (place.y - place.line_top) as f32;
                        let (size, font) = (text_size(font) as f32, symbol.font);
                        match run {
                            Run::Glyph(character, glyph) => Shape::Glyph {
                                x,
                                y,
                                rise,
                                size,
                                font,
                                id: glyph.id,
                                character,
                                is_shadow,
                            },
                            Run::Fallback(at, text) => Shape::Text {
                                x,
                                y,
                                rise,
                                size,
                                text: symbol.fallback(at, text),
                                is_shadow,
                            },
                        }
                    };
                    if let Some(offset) = place.shadow {
                        self.push(place.color, shape(offset, true));
                    }
                    self.push(place.color, shape([0.0; 2], false));
                    x += advance;
                }
                self.right = self.right.max(x);
                self.text(place.x, text_width(x - place.x), place.line);
            }
            BoxContent::VList(list) => {
                let width = list.width(font, page);
                let strut = length(list.strut, font);
                // From the lower edge, which it can be put into the line by.
                let baseline = place.y + list.line(font).below - length(list.below, font);
                // A list that goes below the baseline has a second column for browsers that would
                // drop its depth. No column is next to that.
                let column = if list.below > 0.0 {
                    DEPTH_COLUMN * page.device_scale
                } else {
                    0.0
                };
                self.right = self.right.max(place.x + width + column);
                for child in &list.children {
                    let [left, right] = child.margin.map(|margin| length(margin, font));
                    let room = width - left - right;
                    let align = if child.is_left {
                        Align::Left
                    } else {
                        place.align
                    };
                    let free = match &child.elem.content {
                        BoxContent::Graphic(graphic) if graphic.fills_column() => 0.0,
                        _ => room - child.width(font, page),
                    };
                    // The child is a line on a strut, from where the list ends up by `top`. A child
                    // that is higher than the strut, because KaTeX was told it is not, ends lower.
                    let LineBox { above, below } = child.elem.line(font, line_height, page);
                    let y = baseline - length(child.top, font) + above.max(strut);
                    let place = Place {
                        x: place.x + left + align.offset(free),
                        y,
                        line_top: y - above,
                        line: [y - above, y + below],
                        width: room,
                        align,
                        ..place
                    };
                    self.paint_line(&child.elem, &place);
                }
            }
            BoxContent::Lap(lap) => {
                let content = lap.inner.advance(font, page);
                let width = content.max(0.0);
                let x = place.align.offset(width - content)
                    + match lap.side {
                        LapSide::Left => -width,
                        LapSide::Center => -part(width, 0.5),
                        LapSide::Right => 0.0,
                    };
                // The content is out of the flow, at the top of the line. With a strut the lap
                // makes one of its own.
                let top = if lap.has_strut {
                    let line = node.line(around.font, around.line_height, page);
                    place.y - line.above
                } else {
                    place.block_top
                };
                let line = lap.inner.line(font, line_height, page);
                let y = top + line.above;
                // It is in one more element if it is centered.
                let children = std::slice::from_ref(&lap.inner);
                let has_box =
                    lap.side == LapSide::Center && does_box_surround(children, font, line_height);
                let place = Place {
                    x: place.x + x,
                    y,
                    line_top: if has_box { y } else { top },
                    block_top: top,
                    line: [top, y + line.below],
                    ..place
                };
                self.paint(&lap.inner, &place);
            }
            BoxContent::Rule(width, height) => {
                let height = border(*height, font) + page.device_scale;
                let rect = Rect {
                    x: place.x as f32,
                    y: (place.y - height) as f32,
                    width: border(*width, font) as f32,
                    height: height as f32,
                };
                self.push(place.color, Shape::Rule(rect));
            }
            BoxContent::Separator(separator) => {
                let height = length(separator.height + separator.depth, font).max(0.0);
                let bottom = place.y + length(separator.depth, font);
                let shape = Shape::Separator {
                    x: (place.x + separator.width(font, page)) as f32,
                    top: (bottom - height) as f32,
                    height: height as f32,
                    thickness: border(separator.thickness, font) as f32,
                    is_dashed: separator.is_dashed,
                };
                self.push(place.color, shape);
            }
            BoxContent::Graphic(graphic) => self.graphic(graphic, &place),
            BoxContent::CdArrow(children) => {
                self.row(children, &place);
                let widths = children.iter().map(|child| child.advance(font, page));
                let width = widths.sum::<f64>();
                let line = node.line(around.font, around.line_height, page);
                let bottom = place.y + line.below;
                let labels = children.iter().filter_map(|child| match &child.content {
                    BoxContent::CdLabel(label) => Some((child, label)),
                    _ => None,
                });
                for (child, label) in labels {
                    let label_font = label.label.font(font);
                    // Its near edge is so far from the other side of the arrow.
                    let side = part(width / 2.0 + CD_LABEL_GAP * label_font, 1.0);
                    let x = if label.is_left {
                        width - side - label.label.block_width(font, page)
                    } else {
                        side
                    };
                    let line = label.label.line(font, line_height, page);
                    let y = bottom - length(label.bottom, label_font) - line.below;
                    let place = Place {
                        x: place.x + x,
                        y,
                        line_top: y - line.above,
                        line: [y - line.above, y + line.below],
                        color: child.color.or(place.color),
                        align: if label.is_left {
                            Align::Left
                        } else {
                            Align::Right
                        },
                        ..place
                    };
                    self.paint_line(&label.label, &place);
                }
            }
            // The arrow places its labels.
            BoxContent::CdLabel(_) => {}
        }
    }

    fn row(&mut self, children: &[LayoutBox], place: &Place) {
        let mut place = *place;
        for child in children {
            self.paint(child, &place);
            place.x += child.advance(place.font, self.page);
        }
    }

    fn graphic(&mut self, graphic: &Graphic, place: &Place) {
        let font = place.font;
        let height = graphic.height(font);
        let rect = Rect {
            x: place.x as f32,
            y: (place.y - height) as f32,
            width: place.width as f32,
            height: height as f32,
        };
        match graphic {
            Graphic::Line { is_dashed, .. } => {
                let shape = Shape::Line {
                    x: rect.x,
                    y: place.y as f32,
                    width: rect.width,
                    thickness: rect.height,
                    is_dashed: *is_dashed,
                };
                self.push(place.color, shape);
            }
            Graphic::Frame {
                background,
                border: thickness,
                border_color,
                is_angle,
                ..
            } => {
                // A frame that has a background shows also where text does not.
                let color = border_color.or(place.color);
                let is_clear = color.is_some_and(|color| color.a == 0);
                let border = if is_clear {
                    0.0
                } else {
                    border(*thickness, font)
                };
                if border > 0.0 || background.is_some_and(|color| color.a > 0) {
                    let shape = Shape::Frame {
                        rect,
                        background: *background,
                        border: border as f32,
                        is_angle: *is_angle,
                    };
                    self.items.push(DisplayItem { color, shape });
                }
            }
            Graphic::Strokes { rises, falls, .. } => {
                let shape = Shape::Strokes {
                    rect,
                    thickness: (STROKE_WIDTH * font) as f32,
                    rises: *rises,
                    falls: *falls,
                };
                self.push(place.color, shape);
            }
            Graphic::Svg { images, .. } => {
                for image in images {
                    let (left, width) = match image.width {
                        SvgWidth::Em(width) => (0.0, length(width, font)),
                        SvgWidth::Part(share) => {
                            let width = part(place.width, share);
                            let left = match image.fit.align() {
                                Align::Left => 0.0,
                                Align::Center => part(place.width, (1.0 - share) / 2.0),
                                Align::Right => place.width - width,
                            };
                            (left, width)
                        }
                    };
                    let shape = Shape::Image {
                        rect: Rect {
                            x: (place.x + left) as f32,
                            width: width as f32,
                            ..rect
                        },
                        path: image.path.clone(),
                        view_box: image.view_box.map(|size| size as f32),
                        fit: image.fit,
                    };
                    self.push(place.color, shape);
                }
            }
        }
    }
}
