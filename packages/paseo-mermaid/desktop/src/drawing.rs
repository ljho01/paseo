//! A finished diagram, ready to draw at any scale.

use std::sync::{Arc, LazyLock};

use gpui::{Hsla, Rgba};
use resvg::usvg::{self, fontdb, FontFamily, FontResolver, ShapeRendering, Tree};
use serde::Deserialize;

use crate::text::{glyphs, Face, Glyph};

/// Lengths are in the diagram's own pixels.
pub struct Drawing {
    pub width: f32,
    pub height: f32,
    /// The x, y, width and height that are fitted into a frame of another size.
    pub view: [f32; 4],
    /// From the bottom up.
    pub layers: Vec<Layer>,
}

pub struct Layer {
    /// From the bottom up, and all under the text.
    pub shapes: Vec<Shapes>,
    pub lines: Vec<Line>,
}

pub struct Shapes {
    /// Drawn without antialiasing, which `raster` makes up for.
    pub tree: Tree,
    /// Whether they are meant to have no antialiasing.
    pub crisp: bool,
}

/// One line of text in one style.
pub struct Line {
    pub x: f32,
    pub baseline: f32,
    pub width: f32,
    pub size: f32,
    pub color: Hsla,
    pub clip: Option<[f32; 4]>,
    pub glyphs: Vec<Glyph>,
}

/// What `isolate-page.ts` answers.
#[derive(Deserialize)]
#[serde(untagged)]
enum Answer {
    Drawn {
        width: f32,
        height: f32,
        view: [f32; 4],
        layers: Vec<LayerData>,
    },
    Failed {},
}

#[derive(Deserialize)]
struct LayerData {
    svg: String,
    crisp: bool,
    outlines: String,
    texts: Vec<TextData>,
}

#[derive(Deserialize)]
struct TextData {
    text: String,
    x: f64,
    y: f64,
    width: f64,
    size: f64,
    families: String,
    weight: f64,
    italic: bool,
    color: String,
    opacity: f32,
    brightness: Option<f32>,
    clip: Option<[f32; 4]>,
}

impl Drawing {
    /// `None` when Mermaid could not draw the diagram. `scale` is how many device
    /// pixels one of its pixels has.
    pub fn parse(answer: &str, scale: f64) -> Result<Option<Drawing>, serde_json::Error> {
        let Answer::Drawn {
            width,
            height,
            view,
            layers,
        } = serde_json::from_str(answer)?
        else {
            return Ok(None);
        };
        let layers = layers.into_iter().map(|layer| Layer {
            // Text gets its antialiasing from the renderer, whatever the shapes get.
            shapes: [(&layer.svg, layer.crisp), (&layer.outlines, true)]
                .into_iter()
                .filter_map(|(svg, crisp)| shapes(svg, crisp))
                .collect(),
            lines: layer.texts.iter().map(|text| line(text, scale)).collect(),
        });
        Ok(Some(Drawing {
            width,
            height,
            view,
            layers: layers.collect(),
        }))
    }
}

fn shapes(svg: &str, crisp: bool) -> Option<Shapes> {
    let tree = parse_svg(svg)?;
    Some(Shapes { tree, crisp })
}

/// The shapes of an SVG document, which has none when it is empty.
pub fn parse_svg(svg: &str) -> Option<Tree> {
    if svg.is_empty() {
        return None;
    }
    // Only text that is drawn as outlines needs them, and finding them takes a while.
    static FONTS: LazyLock<Arc<fontdb::Database>> = LazyLock::new(|| {
        let mut fonts = fontdb::Database::new();
        fonts.load_system_fonts();
        fonts.set_sans_serif_family("Helvetica");
        fonts.set_serif_family("Times");
        fonts.set_monospace_family("Menlo");
        Arc::new(fonts)
    });
    let mut options = usvg::Options {
        shape_rendering: ShapeRendering::CrispEdges,
        ..usvg::Options::default()
    };
    if svg.contains("<text") {
        options.fontdb = FONTS.clone();
        options.font_resolver = FontResolver {
            select_font: Box::new(|font, fonts| select_font(font, fonts)),
            ..FontResolver::default()
        };
    }
    Tree::from_str(svg, &options).ok()
}

/// CSS names a family in any case, but the database only knows its own spelling.
fn select_font(font: &usvg::Font, fonts: &fontdb::Database) -> Option<fontdb::ID> {
    let spelling = |name: &str| {
        let mut names = fonts.faces().flat_map(|face| &face.families);
        let (family, _) = names.find(|(family, _)| family.eq_ignore_ascii_case(name))?;
        Some(fontdb::Family::Name(family))
    };
    let mut families: Vec<_> = font
        .families()
        .iter()
        .filter_map(|family| match family {
            FontFamily::Serif => Some(fontdb::Family::Serif),
            FontFamily::SansSerif => Some(fontdb::Family::SansSerif),
            FontFamily::Cursive => Some(fontdb::Family::Cursive),
            FontFamily::Fantasy => Some(fontdb::Family::Fantasy),
            FontFamily::Monospace => Some(fontdb::Family::Monospace),
            FontFamily::Named(name) => spelling(name),
        })
        .collect();
    families.push(fontdb::Family::Serif);
    fonts.query(&fontdb::Query {
        families: &families,
        weight: fontdb::Weight(font.weight()),
        stretch: fontdb::Stretch::Normal,
        style: match font.style() {
            usvg::FontStyle::Normal => fontdb::Style::Normal,
            usvg::FontStyle::Italic => fontdb::Style::Italic,
            usvg::FontStyle::Oblique => fontdb::Style::Oblique,
        },
    })
}

fn line(data: &TextData, scale: f64) -> Line {
    let face = Face::new(&data.families, data.weight, data.italic);
    Line {
        x: data.x as f32,
        baseline: data.y as f32,
        width: data.width as f32,
        size: data.size as f32,
        color: color(&data.color, data.opacity, data.brightness.unwrap_or(1.)),
        clip: data.clip,
        glyphs: glyphs(&data.text, &face, data.size, scale, data.width),
    }
}

fn color(css: &str, opacity: f32, brightness: f32) -> Hsla {
    let color = css
        .parse()
        .unwrap_or_else(|_| svgtypes::Color::new_rgb(0, 0, 0));
    let [r, g, b, a] =
        [color.red, color.green, color.blue, color.alpha].map(|part| f32::from(part) / 255.);
    let [r, g, b] = [r, g, b].map(|part| (part * brightness).min(1.));
    Rgba {
        r,
        g,
        b,
        a: a * opacity,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_no_drawing() {
        assert!(Drawing::parse(r#"{"failed":true}"#, 2.).unwrap().is_none());
    }

    #[test]
    fn colors_are_what_css_says() {
        assert_eq!(Rgba::from(color("#f00", 1., 1.)), gpui::rgba(0xff0000ff));
        assert_eq!(color("nonsense", 0.5, 1.), gpui::black().opacity(0.5));
        assert_eq!(Rgba::from(color("#f0f", 1., 0.)), gpui::rgba(0x000000ff));
    }
}
