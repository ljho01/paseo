use react_native_gpui::host_component::RichTextAlign;
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Clone, Debug, Deserialize, Default)]
#[allow(dead_code)]
#[serde(rename_all = "camelCase")]
pub struct MarkdownSnapshot {
    /// The bridge's hash of everything the snapshot was built from. It identifies
    /// the content in every cache, so nothing hashes the encoded snapshot.
    #[serde(default)]
    pub content_hash: u64,
    pub ast: AstNode,
    #[serde(default)]
    pub style: MarkdownStyle,
    #[serde(default, rename = "isGFM")]
    pub is_gfm: bool,
    #[serde(default)]
    pub allow_trailing_margin: bool,
    #[serde(default = "default_true")]
    pub selectable: bool,
    /// ARGB of the selection highlight; `0` leaves the choice to the renderer.
    #[serde(default)]
    pub selection_color: u32,
    #[serde(default)]
    pub enable_image_press: bool,
    #[serde(default)]
    pub enable_code_block_press: bool,
    #[serde(default)]
    pub enable_task_list_item_toggle: bool,
    #[serde(default)]
    pub number_of_lines: i32,
    #[serde(default)]
    pub desktop: DesktopOptions,
}

/// What only the desktop build takes, from the `desktop` prop: the parts of the
/// web build's custom renderers that a painted view needs told.
#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopOptions {
    /// Room code blocks and quotes keep free for a control in their corner.
    pub control_room: ControlRoom,
    /// Wraps code instead of scrolling it sideways.
    pub wrap_code: bool,
    /// Tokens of code the app highlighted itself, by [`code_key`]. The bridge
    /// highlights nothing when they are sent.
    pub code_tokens: HashMap<String, String>,
    /// URLs whose links are painted but do nothing.
    pub inert_links: Vec<String>,
    /// Sends the box of every code block and quote, not only the hovered ones.
    pub all_blocks: bool,
    /// Width and height of images whose files the view cannot read, by URL.
    pub image_sizes: HashMap<String, (f32, f32)>,
    /// ARGB of the thumb of a table or formula that scrolls sideways.
    pub scrollbar_color: u32,
    /// What the message named as the source of an image that is shown from elsewhere,
    /// by the URL it is shown from.
    pub image_sources: HashMap<String, String>,
    /// Names the message this Markdown is a part of. A selection inside one message
    /// copies as Markdown, and any other as the text it shows.
    pub copy_group: String,
    /// More of the message is in a view below. The last block keeps the margins of
    /// what is in it, and its own is the gap between the views.
    pub is_followed: bool,
    /// The control JavaScript draws in the corner of a code block or quote. The view
    /// makes it a stop for Tab and tells assistive technology about it.
    pub block_controls: Option<BlockControls>,
    /// The code blocks JavaScript draws something else over.
    pub embeds: Embeds,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Embeds {
    pub language: String,
    /// The room of each, in the order of the document. One without a height shows
    /// its code.
    pub heights: Vec<Option<f32>>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct BlockControls {
    pub code_label: String,
    pub quote_label: String,
    pub size: f32,
    /// How far it is from the top and the right edge of its block.
    pub inset: f32,
    pub radius: f32,
    /// The space between it and its focus ring.
    pub ring_offset: f32,
}

#[derive(Clone, Copy, Debug, Deserialize, Default)]
#[serde(default)]
pub struct ControlRoom {
    pub top: f32,
    pub right: f32,
}

/// Names a piece of code in [`DesktopOptions::code_tokens`]: its length and 32 bit
/// FNV-1a hash, both over UTF-16 units because JavaScript computes it too.
pub fn code_key(code: &str) -> String {
    let (mut length, mut hash) = (0usize, 0x811c_9dc5u32);
    for unit in code.encode_utf16() {
        length += 1;
        hash = (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193);
    }
    format!("{length}:{hash:x}")
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct AstNode {
    #[serde(rename = "type", default)]
    pub node_type: String,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub attributes: Option<HashMap<String, String>>,
    #[serde(default)]
    pub children: Option<Vec<AstNode>>,
    #[serde(default)]
    pub tokens: Option<Vec<(usize, usize, u8)>>,
}

impl AstNode {
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attributes
            .as_ref()
            .and_then(|map| map.get(key))
            .map(String::as_str)
    }

    pub fn children_slice(&self) -> &[AstNode] {
        self.children.as_deref().unwrap_or(&[])
    }

    /// The text of the node without its marks: line breaks are spaces and a
    /// picture is its description.
    pub fn plain_text(&self) -> String {
        let mut text = String::new();
        self.collect_text(&mut text);
        text
    }

    fn collect_text(&self, out: &mut String) {
        if matches!(self.node_type.as_str(), "SoftBreak" | "LineBreak") {
            out.push(' ');
        } else if let Some(alt) = self.attr("alt") {
            out.push_str(alt);
        } else if let Some(content) = &self.content {
            out.push_str(content);
        } else {
            for child in self.children_slice() {
                child.collect_text(out);
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BlockStyle {
    #[serde(default)]
    pub font_size: f32,
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_weight: String,
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub margin_top: f32,
    #[serde(default)]
    pub margin_bottom: f32,
    #[serde(default)]
    pub line_height: f32,
    #[serde(default)]
    pub text_align: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AdmonitionColors {
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub background_color: u32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AdmonitionsStyle {
    #[serde(default)]
    pub note: AdmonitionColors,
    #[serde(default)]
    pub tip: AdmonitionColors,
    #[serde(default)]
    pub important: AdmonitionColors,
    #[serde(default)]
    pub warning: AdmonitionColors,
    #[serde(default)]
    pub caution: AdmonitionColors,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[allow(dead_code)]
#[serde(rename_all = "camelCase")]
pub struct BlockquoteStyle {
    #[serde(default)]
    pub font_size: f32,
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_weight: String,
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub margin_top: f32,
    #[serde(default)]
    pub margin_bottom: f32,
    #[serde(default)]
    pub line_height: f32,
    #[serde(default)]
    pub border_color: u32,
    #[serde(default)]
    pub border_width: f32,
    #[serde(default)]
    pub gap_width: f32,
    #[serde(default)]
    pub background_color: u32,
    #[serde(default)]
    pub border_radius: f32,
    #[serde(default)]
    pub padding: f32,
    #[serde(default)]
    pub admonitions: AdmonitionsStyle,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ListStyle {
    #[serde(default)]
    pub font_size: f32,
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_weight: String,
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub margin_top: f32,
    #[serde(default)]
    pub margin_bottom: f32,
    #[serde(default)]
    pub line_height: f32,
    #[serde(default)]
    pub bullet_color: u32,
    #[serde(default)]
    pub bullet_size: f32,
    #[serde(default)]
    pub marker_min_width: f32,
    #[serde(default)]
    pub marker_color: u32,
    #[serde(default)]
    pub marker_font_weight: String,
    #[serde(default)]
    pub gap_width: f32,
    #[serde(default)]
    pub margin_left: f32,
    #[serde(default)]
    pub item_spacing: f32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyntaxColors {
    #[serde(default)]
    pub keyword: u32,
    #[serde(default)]
    pub comment: u32,
    #[serde(default)]
    pub string: u32,
    #[serde(default)]
    pub number: u32,
    #[serde(default)]
    pub literal: u32,
    #[serde(default)]
    pub function: u32,
    #[serde(default)]
    pub definition: u32,
    #[serde(default, rename = "classColor")]
    pub class_color: u32,
    #[serde(default, rename = "type")]
    pub type_color: u32,
    #[serde(default)]
    pub tag: u32,
    #[serde(default)]
    pub attribute: u32,
    #[serde(default)]
    pub property: u32,
    #[serde(default)]
    pub variable: u32,
    #[serde(default, rename = "operatorColor")]
    pub operator_color: u32,
    #[serde(default)]
    pub punctuation: u32,
    #[serde(default)]
    pub regexp: u32,
    #[serde(default)]
    pub escape: u32,
    #[serde(default)]
    pub meta: u32,
    #[serde(default)]
    pub heading: u32,
    #[serde(default)]
    pub link: u32,
    #[serde(default)]
    pub diff_addition: u32,
    #[serde(default)]
    pub diff_deletion: u32,
}

impl SyntaxColors {
    /// Maps C++ `HighlightTokenType` discriminants to foreground ARGB.
    pub fn color_for(&self, token_type: u8, fallback: u32) -> u32 {
        let color = match token_type {
            0 => self.keyword,
            1 => self.comment,
            2 => self.string,
            3 => self.number,
            4 => self.literal,
            5 => self.function,
            6 => self.definition,
            7 => self.class_color,
            8 => self.type_color,
            9 => self.tag,
            10 => self.attribute,
            11 => self.property,
            12 => self.variable,
            13 => self.operator_color,
            14 => self.punctuation,
            15 => self.regexp,
            16 => self.escape,
            17 => self.meta,
            18 => self.heading,
            19 => self.link,
            20 => self.diff_addition,
            21 => self.diff_deletion,
            _ => 0,
        };
        if color != 0 {
            color
        } else {
            fallback
        }
    }
}

#[derive(Clone, Debug, Deserialize, Default)]
#[allow(dead_code)]
#[serde(rename_all = "camelCase")]
pub struct CodeBlockStyle {
    #[serde(default)]
    pub font_size: f32,
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_weight: String,
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub margin_top: f32,
    #[serde(default)]
    pub margin_bottom: f32,
    #[serde(default)]
    pub line_height: f32,
    #[serde(default)]
    pub background_color: u32,
    #[serde(default)]
    pub border_color: u32,
    #[serde(default)]
    pub border_radius: f32,
    #[serde(default)]
    pub border_width: f32,
    #[serde(default)]
    pub padding: f32,
    #[serde(default)]
    pub syntax_colors: SyntaxColors,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LinkStyle {
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub background_color: u32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StrongStyle {
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_weight: String,
    #[serde(default)]
    pub color: u32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EmphasisStyle {
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_style: String,
    #[serde(default)]
    pub color: u32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ColorOnlyStyle {
    #[serde(default)]
    pub color: u32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[allow(dead_code)]
#[serde(rename_all = "camelCase")]
pub struct CodeStyle {
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_size: f32,
    #[serde(default)]
    pub font_scale: f32,
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub background_color: u32,
    #[serde(default)]
    pub border_color: u32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThematicBreakStyle {
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub height: f32,
    #[serde(default)]
    pub margin_top: f32,
    #[serde(default)]
    pub margin_bottom: f32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TableStyle {
    #[serde(default)]
    pub font_size: f32,
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_weight: String,
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub margin_top: f32,
    #[serde(default)]
    pub margin_bottom: f32,
    #[serde(default)]
    pub line_height: f32,
    #[serde(default)]
    pub header_font_family: String,
    #[serde(default)]
    pub header_background_color: u32,
    #[serde(default)]
    pub header_text_color: u32,
    #[serde(default)]
    pub row_even_background_color: u32,
    #[serde(default)]
    pub row_odd_background_color: u32,
    #[serde(default)]
    pub border_color: u32,
    #[serde(default)]
    pub border_width: f32,
    #[serde(default)]
    pub border_radius: f32,
    #[serde(default)]
    pub cell_padding_horizontal: f32,
    #[serde(default)]
    pub cell_padding_vertical: f32,
    /// Shrinks the table to its content and puts it at this side; empty fills the
    /// width.
    #[serde(default)]
    pub align: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TaskListStyle {
    #[serde(default)]
    pub checked_color: u32,
    #[serde(default)]
    pub border_color: u32,
    #[serde(default)]
    pub checkbox_size: f32,
    #[serde(default)]
    pub checkbox_border_radius: f32,
    #[serde(default)]
    pub checkmark_color: u32,
    #[serde(default)]
    pub checked_text_color: u32,
    #[serde(default)]
    pub checked_strikethrough: bool,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HighlightStyle {
    #[serde(default)]
    pub color: u32,
    #[serde(default)]
    pub background_color: u32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImageStyle {
    #[serde(default)]
    pub height: f32,
    #[serde(default)]
    pub max_height: f32,
    #[serde(default)]
    pub aspect_ratio: f32,
    #[serde(default)]
    pub resize_mode: String,
    #[serde(default)]
    pub border_radius: f32,
    #[serde(default)]
    pub margin_top: f32,
    #[serde(default)]
    pub margin_bottom: f32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InlineImageStyle {
    #[serde(default)]
    pub size: f32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoStyle {
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub border_radius: f32,
    pub aspect_ratio: f32,
    pub background_color: u32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptStyle {
    pub font_scale: f32,
    /// How far the text moves from the baseline, in its own ems.
    pub baseline_offset_scale: f32,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MathStyle {
    pub font_size: f32,
    pub color: u32,
    pub background_color: u32,
    pub padding: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub text_align: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LinkVariantStyle {
    #[serde(default)]
    pub pattern: String,
    #[serde(default)]
    pub color: u32,
    #[serde(default = "default_true")]
    pub underline: bool,
    #[serde(default)]
    pub background_color: u32,
    #[serde(default)]
    pub font_family: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MarkdownStyle {
    #[serde(default)]
    pub paragraph: BlockStyle,
    #[serde(default)]
    pub h1: BlockStyle,
    #[serde(default)]
    pub h2: BlockStyle,
    #[serde(default)]
    pub h3: BlockStyle,
    #[serde(default)]
    pub h4: BlockStyle,
    #[serde(default)]
    pub h5: BlockStyle,
    #[serde(default)]
    pub h6: BlockStyle,
    #[serde(default)]
    pub blockquote: BlockquoteStyle,
    #[serde(default)]
    pub list: ListStyle,
    #[serde(default)]
    pub code_block: CodeBlockStyle,
    #[serde(default)]
    pub link: LinkStyle,
    #[serde(default)]
    pub link_variants: Vec<LinkVariantStyle>,
    #[serde(default)]
    pub strong: StrongStyle,
    #[serde(default)]
    pub em: EmphasisStyle,
    #[serde(default)]
    pub strikethrough: ColorOnlyStyle,
    #[serde(default)]
    pub underline: ColorOnlyStyle,
    #[serde(default)]
    pub code: CodeStyle,
    #[serde(default)]
    pub thematic_break: ThematicBreakStyle,
    #[serde(default)]
    pub table: TableStyle,
    #[serde(default)]
    pub task_list: TaskListStyle,
    #[serde(default)]
    pub highlight: HighlightStyle,
    #[serde(default)]
    pub image: ImageStyle,
    #[serde(default)]
    pub inline_image: InlineImageStyle,
    #[serde(default)]
    pub video: VideoStyle,
    #[serde(default)]
    pub superscript: ScriptStyle,
    #[serde(default)]
    pub subscript: ScriptStyle,
    #[serde(default)]
    pub math: MathStyle,
    #[serde(default)]
    pub inline_math: ColorOnlyStyle,
}

impl MarkdownStyle {
    /// Replaces what the blocks are laid out with, the sizes of fonts left out, by what
    /// `length` makes of it.
    pub fn set_lengths(&mut self, length: impl Fn(f32) -> f32) {
        let set = |lengths: &mut [&mut f32]| {
            for value in lengths {
                **value = length(**value);
            }
        };
        for block in [
            &mut self.paragraph,
            &mut self.h1,
            &mut self.h2,
            &mut self.h3,
            &mut self.h4,
            &mut self.h5,
            &mut self.h6,
        ] {
            set(&mut [
                &mut block.margin_top,
                &mut block.margin_bottom,
                &mut block.line_height,
            ]);
        }
        let quote = &mut self.blockquote;
        set(&mut [
            &mut quote.margin_top,
            &mut quote.margin_bottom,
            &mut quote.line_height,
            &mut quote.gap_width,
            &mut quote.padding,
        ]);
        let list = &mut self.list;
        set(&mut [
            &mut list.margin_top,
            &mut list.margin_bottom,
            &mut list.line_height,
            &mut list.marker_min_width,
            &mut list.gap_width,
            &mut list.margin_left,
            &mut list.item_spacing,
        ]);
        let code = &mut self.code_block;
        set(&mut [
            &mut code.margin_top,
            &mut code.margin_bottom,
            &mut code.line_height,
            &mut code.padding,
        ]);
        let table = &mut self.table;
        set(&mut [
            &mut table.margin_top,
            &mut table.margin_bottom,
            &mut table.line_height,
            &mut table.cell_padding_horizontal,
            &mut table.cell_padding_vertical,
        ]);
        set(&mut [
            &mut self.thematic_break.margin_top,
            &mut self.thematic_break.margin_bottom,
            &mut self.image.margin_top,
            &mut self.image.margin_bottom,
            &mut self.math.margin_top,
            &mut self.math.margin_bottom,
            &mut self.math.padding,
        ]);
    }
}

/// The families of a CSS list that can be used, as a list again: the first one is for
/// all text, the others for the characters it lacks. Empty for the interface font
/// alone. `installed` finds a family under a name.
pub fn usable_families(
    families: &str,
    installed: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let mut usable: Vec<String> = Vec::new();
    for family in families.split(',') {
        let name = family.trim().trim_matches(|c| c == '"' || c == '\'');
        let family = match name {
            "" => None,
            "normal" | "System" | "sans-serif" | "system-ui" | "-apple-system"
            | "BlinkMacSystemFont" | INTERFACE_FONT => Some(INTERFACE_FONT.to_string()),
            "monospace" | "ui-monospace" => Some("monospace".to_string()),
            name => installed(name),
        };
        usable.extend(family.filter(|family| !usable.contains(family)));
    }
    match usable.as_slice() {
        [] => None,
        [only] if only == INTERFACE_FONT => Some(String::new()),
        _ => Some(usable.join(", ")),
    }
}

const INTERFACE_FONT: &str = ".SystemUIFont";

pub fn parse_font_weight(weight: &str) -> u16 {
    let trimmed = weight.trim();
    if trimmed.eq_ignore_ascii_case("bold") {
        return 700;
    }
    if trimmed.eq_ignore_ascii_case("semibold") {
        return 600;
    }
    if trimmed.eq_ignore_ascii_case("medium") {
        return 500;
    }
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("normal") {
        return 400;
    }
    trimmed.parse::<u16>().unwrap_or(400).clamp(100, 900)
}

pub fn argb_or(value: u32, fallback: u32) -> u32 {
    if value >> 24 == 0 {
        fallback
    } else {
        value
    }
}

pub fn hs_color(argb: u32) -> gpui::Hsla {
    let a = ((argb >> 24) & 0xFF) as f32 / 255.0;
    let r = ((argb >> 16) & 0xFF) as f32 / 255.0;
    let g = ((argb >> 8) & 0xFF) as f32 / 255.0;
    let b = (argb & 0xFF) as f32 / 255.0;
    gpui::Rgba { r, g, b, a }.into()
}

pub fn text_align_of(align: &str) -> RichTextAlign {
    match align.trim() {
        "center" => RichTextAlign::Center,
        "right" => RichTextAlign::Right,
        "left" => RichTextAlign::Left,
        _ => RichTextAlign::Natural,
    }
}

impl MarkdownStyle {
    pub fn heading_style(&self, level: usize) -> &BlockStyle {
        match level {
            1 => &self.h1,
            2 => &self.h2,
            3 => &self.h3,
            4 => &self.h4,
            5 => &self.h5,
            _ => &self.h6,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_list_keeps_the_families_that_are_installed() {
        let installed = |name: &str| (name.to_lowercase() == "monaco").then(|| "Monaco".into());
        let usable = |families: &str| usable_families(families, installed);
        assert_eq!(usable("Monaco").as_deref(), Some("Monaco"));
        assert_eq!(
            usable("'Fira Code', \"monaco\", Menlo, monospace").as_deref(),
            Some("Monaco, monospace")
        );
        assert_eq!(usable("Inter, system-ui, sans-serif").as_deref(), Some(""));
        assert_eq!(
            usable("system-ui, 'Segoe UI', Monaco, sans-serif").as_deref(),
            Some(".SystemUIFont, Monaco")
        );
        assert_eq!(usable("Fira Code"), None);
        assert_eq!(usable(""), None);
    }

    #[test]
    fn paints_each_highlight_role_from_its_own_style_key() {
        // The keys of `CodeHighlightRole`, in `HighlightTokenType` order.
        let roles: Vec<String> =
            serde_json::from_str(include_str!("../../src/codeHighlightRoles.json"))
                .expect("role list");
        assert_eq!(roles.len(), 22);

        let json: serde_json::Map<String, serde_json::Value> = roles
            .iter()
            .enumerate()
            .map(|(index, role)| {
                let key = match role.as_str() {
                    "class" => "classColor",
                    "operator" => "operatorColor",
                    other => other,
                };
                (key.to_string(), serde_json::json!(index as u32 + 1))
            })
            .collect();
        let colors: SyntaxColors =
            serde_json::from_value(serde_json::Value::Object(json)).expect("syntax colors");

        for (index, role) in roles.iter().enumerate() {
            assert_eq!(colors.color_for(index as u8, 0), index as u32 + 1, "{role}");
        }
    }
}
