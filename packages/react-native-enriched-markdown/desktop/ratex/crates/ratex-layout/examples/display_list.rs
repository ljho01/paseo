//! Prints what to draw for formulas, for `scripts/compare-pictures.mjs`.
//!
//! Reads `{"formulas": [[formula, display], …], "fontSize": 1000, "deviceScale": 1, "advances":
//! {"[font, whether it is the last, missing, size] text": width}}` and writes a line for each formula, with lengths in physical pixels.

use std::cell::Cell;
use std::collections::HashMap;
use std::io::{BufWriter, Read, Write};

use ratex_layout::{
    display_list, Base, DisplayItem, DisplayList, FallbackFonts, FallbackText, Page, Rect, Shape,
};
use ratex_types::{Color, PathCommand};
use serde_json::{json, Value};

/// By [`fallback_key`].
struct Advances(HashMap<String, f64>);

fn fallback_key(text: &FallbackText, size: f32) -> String {
    let font = json!([text.font.as_str(), text.is_last_font, text.missing, size]);
    format!("{font} {}", text.text)
}

impl FallbackFonts for Advances {
    fn advance(&self, text: &FallbackText, size: f64) -> f64 {
        let key = fallback_key(text, size as f32);
        self.0.get(&key).copied().unwrap_or_default()
    }
}

fn color(color: Option<Color>) -> Value {
    color.map_or(Value::Null, |Color { r, g, b, a }| {
        json!([r, g, b, f32::from(a) / 255.0])
    })
}

fn rect(rect: &Rect) -> Value {
    json!([rect.x, rect.y, rect.width, rect.height])
}

fn item(item: &DisplayItem) -> Value {
    let mut value = match &item.shape {
        Shape::Glyph {
            x,
            y,
            size,
            font,
            character,
            is_shadow,
            ..
        } => json!({
            "kind": "text", "text": character, "font": font.as_str(), "at": [x, y],
            "size": size, "shadow": is_shadow,
        }),
        Shape::Text {
            x,
            y,
            size,
            text,
            is_shadow,
            ..
        } => json!({
            "kind": "text", "text": text.text, "font": text.font.as_str(), "at": [x, y],
            "size": size, "shadow": is_shadow, "fallback": fallback_key(text, *size),
        }),
        Shape::Line {
            x,
            y,
            width,
            thickness,
            is_dashed,
        } => json!({
            "kind": "line", "at": [x, y, width], "thickness": thickness, "dashed": is_dashed,
        }),
        Shape::Separator {
            x,
            top,
            height,
            thickness,
            is_dashed,
        } => json!({
            "kind": "separator", "at": [x, top, height], "thickness": thickness,
            "dashed": is_dashed,
        }),
        Shape::Rule(at) => json!({"kind": "rule", "at": rect(at)}),
        Shape::Frame {
            rect: at,
            background,
            border,
            is_angle,
        } => json!({
            "kind": "frame", "at": rect(at), "background": color(*background),
            "border": border, "angle": is_angle,
        }),
        Shape::Strokes {
            rect: at,
            thickness,
            rises,
            falls,
        } => json!({
            "kind": "strokes", "at": rect(at), "thickness": thickness, "rises": rises,
            "falls": falls,
        }),
        Shape::Image {
            rect: at,
            path,
            view_box,
            fit,
        } => {
            let (scale, offset) = fit.place(*view_box, *at);
            let point = |x: &f32, y: &f32| [x * scale[0] + offset[0], y * scale[1] + offset[1]];
            let path = path.iter().map(|command| match command {
                PathCommand::MoveTo { x, y } => json!(["M", point(x, y)]),
                PathCommand::LineTo { x, y } => json!(["L", point(x, y)]),
                PathCommand::CubicTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => json!(["C", point(x1, y1), point(x2, y2), point(x, y)]),
                PathCommand::Close => json!(["Z"]),
            });
            json!({"kind": "image", "at": rect(at), "path": path.collect::<Vec<_>>()})
        }
    };
    value["color"] = color(item.color);
    value
}

fn base(base: &Base, list: &DisplayList) -> Value {
    let items = list.items[base.items.clone()].iter().map(item);
    json!({
        "width": base.width,
        "above": base.above,
        "below": base.below,
        "items": items.collect::<Vec<_>>(),
    })
}

fn main() {
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .expect("standard input");
    let input: Value = serde_json::from_str(&input).expect("JSON");
    let advances = input["advances"].as_object().into_iter().flatten();
    let advances = Advances(
        advances
            .filter_map(|(key, advance)| Some((key.clone(), advance.as_f64()?)))
            .collect(),
    );
    let mut output = BufWriter::new(std::io::stdout().lock());
    for formula in input["formulas"].as_array().into_iter().flatten() {
        let source = formula[0].as_str().unwrap_or_default();
        let is_display = formula[1] == true;
        let page = Page {
            font_size: input["fontSize"].as_f64().expect("a font size"),
            device_scale: input["deviceScale"].as_f64().expect("a scale"),
            fallback: &advances,
            equations: Cell::new(0),
        };
        let value = match display_list(source, is_display, &page) {
            Ok(list) => {
                let lines = list.lines.iter().map(|line| {
                    let bases = line.bases.iter().map(|part| base(part, &list));
                    json!({"baseline": line.baseline, "bases": bases.collect::<Vec<_>>()})
                });
                json!({
                    "lines": lines.collect::<Vec<_>>(),
                    "tag": list.tag.as_ref().map(|tag| {
                        let mut value = base(&tag.base, &list);
                        value["baseline"] = tag.baseline.into();
                        value
                    }),
                })
            }
            Err(error) => json!({"error": error.to_string(), "internal": error.is_internal}),
        };
        writeln!(output, "{value}").expect("standard output");
    }
}
