use std::collections::HashMap;

use ratex_lexer::token::Token;
use smol_str::SmolStr;

use crate::error::{ParseError, ParseResult};
use crate::functions::size_value;
use crate::macro_expander::MacroDefinition;
use crate::parse_node::{AlignSpec, ArrayTag, AtomFamily, Mode, ParseNode, StyleStr};
use crate::parser::Parser;

// ── Environment registry ─────────────────────────────────────────────────

pub struct EnvContext<'a, 'b> {
    pub mode: Mode,
    pub env_name: SmolStr,
    pub parser: &'a mut Parser<'b>,
}

pub type EnvHandler = fn(ctx: &mut EnvContext, args: Vec<ParseNode>) -> ParseResult<ParseNode>;

pub struct EnvSpec {
    pub num_args: usize,
    pub handler: EnvHandler,
}

pub static ENVIRONMENTS: std::sync::LazyLock<HashMap<&'static str, EnvSpec>> =
    std::sync::LazyLock::new(|| {
        let mut map = HashMap::new();
        register_array(&mut map);
        register_matrix(&mut map);
        register_cases(&mut map);
        register_align(&mut map);
        register_gathered(&mut map);
        register_equation(&mut map);
        register_smallmatrix(&mut map);
        register_alignat(&mut map);
        register_subarray(&mut map);
        register_cd(&mut map);
        map
    });

fn define(
    map: &mut HashMap<&'static str, EnvSpec>,
    names: &[&'static str],
    num_args: usize,
    handler: EnvHandler,
) {
    for name in names {
        map.insert(name, EnvSpec { num_args, handler });
    }
}

// ── ArrayConfig ──────────────────────────────────────────────────────────

#[derive(Default)]
pub struct ArrayConfig {
    pub hskip_before_and_after: Option<bool>,
    pub add_jot: Option<bool>,
    pub cols: Option<Vec<AlignSpec>>,
    pub arraystretch: Option<f64>,
    pub col_separation_type: Option<&'static str>,
    /// Whether rows have a tag, and whether they are numbered if they have none of their own.
    pub auto_tag: Option<bool>,
    pub single_row: bool,
    pub empty_single_row: bool,
    pub max_num_cols: Option<usize>,
}

fn align_spec(align: &str, pregap: Option<f64>, postgap: Option<f64>) -> AlignSpec {
    AlignSpec::Align {
        align: align.into(),
        pregap,
        postgap,
    }
}

// ── parseArray ───────────────────────────────────────────────────────────

/// Read the \hline and \hdashline commands before a row. True stands for a dashed one.
fn get_hlines(parser: &mut Parser) -> ParseResult<Vec<bool>> {
    let mut hline_info = Vec::new();
    parser.consume_spaces()?;
    if parser.fetch()?.text == "\\relax" {
        // \relax is an artifact of the \cr macro
        parser.consume();
        parser.consume_spaces()?;
    }
    loop {
        let is_dashed = match parser.fetch()?.text.as_str() {
            "\\hline" => false,
            "\\hdashline" => true,
            _ => return Ok(hline_info),
        };
        hline_info.push(is_dashed);
        parser.consume();
        parser.consume_spaces()?;
    }
}

/// Close a row: what tag it has, or whether it gets a number.
fn end_row(parser: &mut Parser, auto_tag: bool) -> ParseResult<ArrayTag> {
    let macros = &parser.gullet.macros;
    if macros.has("\\df@tag") {
        let tag = parser.subparse([Token::new("\\df@tag", 0, 0)])?;
        parser.gullet.macros.set_global("\\df@tag".into(), None);
        return Ok(ArrayTag::Explicit(tag));
    }
    let is_numbered = match macros.get("\\@eqnsw") {
        Some(MacroDefinition::Text(value)) => value == "1",
        _ => false,
    };
    Ok(ArrayTag::Auto(auto_tag && is_numbered))
}

fn begin_row(parser: &mut Parser, auto_tag: Option<bool>) {
    if auto_tag == Some(true) {
        let numbered = MacroDefinition::Text("1".into());
        parser
            .gullet
            .macros
            .set_global("\\@eqnsw".into(), Some(numbered));
    }
}

/// Parse the body of the environment, with rows delimited by `\\` and
/// columns delimited by `&`, and create a nested list in row-major order
/// with one group per cell. If given an optional argument `style`
/// ("text", "display", etc.), then each cell is cast into that style.
fn parse_array(
    parser: &mut Parser,
    config: ArrayConfig,
    style: Option<StyleStr>,
) -> ParseResult<ParseNode> {
    parser.gullet.macros.begin_group();
    if !config.single_row {
        // \cr is equivalent to \\ without the optional size argument (see below)
        // TODO: provide helpful error when \cr is used outside array environment
        let new_row = MacroDefinition::Text("\\\\\\relax".into());
        parser.gullet.macros.set("\\cr".into(), Some(new_row));
    }

    // Get current arraystretch if it's not set by the environment
    let arraystretch = match config.arraystretch {
        Some(arraystretch) => arraystretch,
        None => match parser.gullet.expand_macro_as_text("\\arraystretch")? {
            None => 1.0,
            Some(text) => leading_number(&text)
                .filter(|&stretch| stretch > 0.0)
                .ok_or_else(|| ParseError::msg(format!("Invalid \\arraystretch: {text}")))?,
        },
    };

    // Start group for first cell
    parser.gullet.macros.begin_group();

    let mut row: Vec<ParseNode> = Vec::new();
    let mut body: Vec<Vec<ParseNode>> = Vec::new();
    let mut row_gaps = Vec::new();
    let mut hlines_before_row = Vec::new();
    let mut tags = config.auto_tag.map(|_| Vec::new());

    begin_row(parser, config.auto_tag);

    // Test for \hline at the top of the array.
    hlines_before_row.push(get_hlines(parser)?);

    loop {
        // Parse each cell in its own group (namespace)
        let break_on = if config.single_row { "\\end" } else { "\\\\" };
        let cell = parser.parse_expression(false, Some(break_on))?;
        parser.gullet.macros.end_group();
        parser.gullet.macros.begin_group();

        let is_empty_cell = cell.is_empty() && style.is_some();
        let mut cell = ParseNode::OrdGroup {
            mode: parser.mode,
            body: cell,
            semisimple: None,
            loc: None,
        };
        if let Some(style) = style {
            cell = ParseNode::Styling {
                mode: parser.mode,
                style,
                reset_font: true,
                body: vec![cell],
                loc: None,
            };
        }
        row.push(cell);

        let next = parser.fetch()?.text.clone();
        match next.as_str() {
            "&" => {
                if config.max_num_cols == Some(row.len())
                    && (config.single_row || config.col_separation_type.is_some())
                {
                    // {equation} or {split}
                    let token = parser.fetch()?;
                    return Err(ParseError::new("Too many tab characters: &", Some(token)));
                }
                parser.consume();
            }
            "\\end" => {
                if let (Some(tags), Some(auto_tag)) = (&mut tags, config.auto_tag) {
                    tags.push(end_row(parser, auto_tag)?);
                }
                // Arrays terminate newlines with `\crcr` which consumes a `\cr` if
                // the last line is empty.  However, AMS environments keep the
                // empty row if it's the only one.
                // NOTE: Currently, `cell` is the last item added into `row`.
                let is_dropped = row.len() == 1
                    && is_empty_cell
                    && !(body.is_empty() && config.empty_single_row);
                if !is_dropped {
                    body.push(row);
                }
                if hlines_before_row.len() < body.len() + 1 {
                    hlines_before_row.push(Vec::new());
                }
                break;
            }
            "\\\\" => {
                parser.consume();
                // \def\Let@{\let\\\math@cr}
                // \def\math@cr{...\math@cr@}
                // \def\math@cr@{\new@ifnextchar[\math@cr@@{\math@cr@@[\z@]}}
                // \def\math@cr@@[#1]{...\math@cr@@@...}
                // \def\math@cr@@@{\cr}
                let size = if parser.gullet.future()?.text == " " {
                    None
                } else {
                    parser.parse_size_group(true)?
                };
                row_gaps.push(size.map(size_value));
                if let (Some(tags), Some(auto_tag)) = (&mut tags, config.auto_tag) {
                    tags.push(end_row(parser, auto_tag)?);
                }

                // check for \hline(s) following the row separator
                hlines_before_row.push(get_hlines(parser)?);

                body.push(std::mem::take(&mut row));
                begin_row(parser, config.auto_tag);
            }
            _ => {
                let token = parser.fetch()?;
                return Err(ParseError::new(
                    "Expected & or \\\\ or \\cr or \\end",
                    Some(token),
                ));
            }
        }
    }

    // End cell group
    parser.gullet.macros.end_group();
    // End array group defining \cr
    parser.gullet.macros.end_group();

    Ok(ParseNode::Array {
        mode: parser.mode,
        body,
        row_gaps,
        hlines_before_row,
        cols: config.cols,
        col_separation_type: config.col_separation_type.map(SmolStr::new_static),
        hskip_before_and_after: config.hskip_before_and_after,
        add_jot: config.add_jot,
        arraystretch,
        tags,
        loc: None,
    })
}

/// The number at the start of a text, as JavaScript's `parseFloat` reads it.
fn leading_number(text: &str) -> Option<f64> {
    let text = text.trim_start();
    let mut has_point = false;
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    let length = unsigned
        .find(|ch: char| match ch {
            '.' => std::mem::replace(&mut has_point, true),
            _ => !ch.is_ascii_digit(),
        })
        .unwrap_or(unsigned.len());
    text[..text.len() - unsigned.len() + length].parse().ok()
}

// Decides on a style for cells in an array according to whether the given
// environment name starts with the letter 'd'.
fn d_cell_style(env_name: &str) -> StyleStr {
    if env_name.starts_with('d') {
        StyleStr::Display
    } else {
        StyleStr::Text
    }
}

fn validate_ams_environment_context(ctx: &EnvContext) -> ParseResult<()> {
    if ctx.parser.display_mode {
        return Ok(());
    }
    Err(ParseError::msg(format!(
        "{{{}}} can be used only in display mode.",
        ctx.env_name
    )))
}

// autoTag (an argument to parseArray) can be one of three values:
// * undefined: Regular (not-top-level) array; no tags on each row
// * true: Automatic equation numbering, overridable by \tag
// * false: Tags allowed on each row, but no automatic numbering
// This function *doesn't* work with the "split" environment name.
fn get_auto_tag(name: &str) -> Option<bool> {
    (!name.contains("ed")).then(|| !name.contains('*'))
}

/// The columns that the argument of {array} and {subarray} asks for.
fn column_specs(
    arg: ParseNode,
    spec: fn(&str) -> Option<AlignSpec>,
) -> ParseResult<Vec<AlignSpec>> {
    // Since no types are specified above, the two possibilities are
    // - The argument is wrapped in {} or [], in which case Parser's
    //   parseGroup() returns an "ordgroup" wrapping some symbol node.
    // - The argument is a bare symbol node.
    ParseNode::ord_argument(arg)
        .iter()
        .map(|node| {
            let Some(text) = node.symbol_text() else {
                return Err(ParseError::internal(
                    "Expected node of symbol group type, but got another",
                ));
            };
            spec(text).ok_or_else(|| ParseError::msg(format!("Unknown column alignment: {text}")))
        })
        .collect()
}

// ── array, darray ────────────────────────────────────────────────────────

// Arrays are part of LaTeX, defined in lttab.dtx so its documentation
// is part of the source2e.pdf file of LaTeX2e source documentation.
// {darray} is an {array} environment where cells are set in \displaystyle,
// as defined in nccmath.sty.
fn register_array(map: &mut HashMap<&'static str, EnvSpec>) {
    define(map, &["array", "darray"], 1, |ctx, args| {
        let cols = column_specs(args.into_iter().next().unwrap(), |text| match text {
            "l" | "c" | "r" => Some(align_spec(text, None, None)),
            "|" | ":" => Some(AlignSpec::Separator {
                separator: text.into(),
            }),
            _ => None,
        })?;
        let config = ArrayConfig {
            hskip_before_and_after: Some(true), // \@preamble in lttab.dtx
            max_num_cols: Some(cols.len()),
            cols: Some(cols),
            ..ArrayConfig::default()
        };
        parse_array(ctx.parser, config, Some(d_cell_style(&ctx.env_name)))
    });
}

// ── matrix and its relatives ─────────────────────────────────────────────

// The matrix environments of amsmath builds on the array environment
// of LaTeX, which is discussed above.
// The mathtools package adds starred versions of the same environments.
// These have an optional argument to choose left|center|right justification.
fn register_matrix(map: &mut HashMap<&'static str, EnvSpec>) {
    define(
        map,
        &[
            "matrix", "pmatrix", "bmatrix", "Bmatrix", "vmatrix", "Vmatrix", "matrix*", "pmatrix*",
            "bmatrix*", "Bmatrix*", "vmatrix*", "Vmatrix*",
        ],
        0,
        handle_matrix,
    );
}

fn handle_matrix(ctx: &mut EnvContext, _args: Vec<ParseNode>) -> ParseResult<ParseNode> {
    let delimiters = match ctx.env_name.trim_end_matches('*') {
        "pmatrix" => Some(("(", ")")),
        "bmatrix" => Some(("[", "]")),
        "Bmatrix" => Some(("\\{", "\\}")),
        "vmatrix" => Some(("|", "|")),
        "Vmatrix" => Some(("\\Vert", "\\Vert")),
        _ => None,
    };
    // \hskip -\arraycolsep in amsmath
    let mut column = align_spec("c", None, None);
    if ctx.env_name.ends_with('*') {
        // It's one of the mathtools starred functions.
        // Parse the optional alignment argument.
        let parser = &mut *ctx.parser;
        parser.consume_spaces()?;
        if parser.fetch()?.text == "[" {
            parser.consume();
            parser.consume_spaces()?;
            let token = parser.fetch()?;
            if !matches!(token.text.as_str(), "l" | "c" | "r") {
                return Err(ParseError::new("Expected l or c or r", Some(token)));
            }
            column = align_spec(&token.text, None, None);
            parser.consume();
            parser.consume_spaces()?;
            parser.expect("]", true)?;
        }
    }
    let config = ArrayConfig {
        hskip_before_and_after: Some(false),
        ..ArrayConfig::default()
    };
    let mut array = parse_array(ctx.parser, config, Some(d_cell_style(&ctx.env_name)))?;
    // Populate cols with the correct number of column alignment specs.
    if let ParseNode::Array { body, cols, .. } = &mut array {
        let num_cols = body.iter().map(Vec::len).max().unwrap_or_default();
        *cols = Some(vec![column; num_cols]);
    }
    Ok(match delimiters {
        Some((left, right)) => left_right(ctx.mode, left, array, right),
        None => array,
    })
}

fn left_right(mode: Mode, left: &'static str, array: ParseNode, right: &'static str) -> ParseNode {
    ParseNode::LeftRight {
        mode,
        body: vec![array],
        left: SmolStr::new_static(left),
        right: SmolStr::new_static(right),
        // \right uninfluenced by \color in array
        right_color: None,
        loc: None,
    }
}

fn register_smallmatrix(map: &mut HashMap<&'static str, EnvSpec>) {
    define(map, &["smallmatrix"], 0, |ctx, _args| {
        let config = ArrayConfig {
            arraystretch: Some(0.5),
            ..ArrayConfig::default()
        };
        let mut array = parse_array(ctx.parser, config, Some(StyleStr::Script))?;
        if let ParseNode::Array {
            col_separation_type,
            ..
        } = &mut array
        {
            *col_separation_type = Some(SmolStr::new_static("small"));
        }
        Ok(array)
    });
}

fn register_subarray(map: &mut HashMap<&'static str, EnvSpec>) {
    define(map, &["subarray"], 1, |ctx, args| {
        // Parsing of {subarray} is similar to {array}
        let cols = column_specs(args.into_iter().next().unwrap(), |text| {
            // {subarray} only recognizes "l" & "c"
            matches!(text, "l" | "c").then(|| align_spec(text, None, None))
        })?;
        let one_column = || ParseError::msg("{subarray} can contain only one column");
        if cols.len() > 1 {
            return Err(one_column());
        }
        let config = ArrayConfig {
            cols: Some(cols),
            hskip_before_and_after: Some(false),
            arraystretch: Some(0.5),
            ..ArrayConfig::default()
        };
        let array = parse_array(ctx.parser, config, Some(StyleStr::Script))?;
        match &array {
            ParseNode::Array { body, .. } if body.first().is_some_and(|row| row.len() > 1) => {
                Err(one_column())
            }
            _ => Ok(array),
        }
    });
}

// ── cases ────────────────────────────────────────────────────────────────

// A cases environment (in amsmath.sty) is almost equivalent to
// \def\arraystretch{1.2}%
// \left\{\begin{array}{@{}l@{\quad}l@{}} … \end{array}\right.
// {dcases} is a {cases} environment where cells are set in \displaystyle,
// as defined in mathtools.sty.
// {rcases} is another mathtools environment. It's brace is on the right side.
fn register_cases(map: &mut HashMap<&'static str, EnvSpec>) {
    let names = ["cases", "dcases", "rcases", "drcases"];
    define(map, &names, 0, |ctx, _args| {
        let config = ArrayConfig {
            arraystretch: Some(1.2),
            cols: Some(vec![
                // TODO(kevinb) get the current style.
                // For now we use the metrics for TEXT style which is what we were
                // doing before.  Before attempting to get the current style we
                // should look at TeX's behavior especially for \over and matrices.
                align_spec("l", Some(0.0), Some(1.0)), // 1em quad
                align_spec("l", Some(0.0), Some(0.0)),
            ]),
            ..ArrayConfig::default()
        };
        let array = parse_array(ctx.parser, config, Some(d_cell_style(&ctx.env_name)))?;
        Ok(if ctx.env_name.contains('r') {
            left_right(ctx.mode, ".", array, "\\}")
        } else {
            left_right(ctx.mode, "\\{", array, ".")
        })
    });
}

// ── align, alignat, split ────────────────────────────────────────────────

// In the align environment, one uses ampersands, &, to specify number of
// columns in each row, and to locate spacing between each column.
// align gets automatic numbering. align* and aligned do not.
// The alignedat environment can be used in math mode.
// Note that we assume \nomallineskiplimit to be zero,
// so that \strut@ is the same as \strut.
fn register_align(map: &mut HashMap<&'static str, EnvSpec>) {
    let names = ["align", "align*", "aligned", "split"];
    define(map, &names, 0, handle_aligned);
}

// alignat environment is like an align environment, but one must explicitly
// specify maximum number of columns in each row, and can adjust spacing between
// each columns.
fn register_alignat(map: &mut HashMap<&'static str, EnvSpec>) {
    let names = ["alignat", "alignat*", "alignedat"];
    define(map, &names, 1, handle_aligned);
}

// Convenience function for align, align*, aligned, alignat, alignat*, alignedat.
fn handle_aligned(ctx: &mut EnvContext, args: Vec<ParseNode>) -> ParseResult<ParseNode> {
    if !ctx.env_name.contains("ed") {
        validate_ams_environment_context(ctx)?;
    }
    let is_split = ctx.env_name == "split";
    let config = ArrayConfig {
        add_jot: Some(true),
        auto_tag: if is_split {
            None
        } else {
            get_auto_tag(&ctx.env_name)
        },
        empty_single_row: true,
        col_separation_type: Some(if ctx.env_name.contains("at") {
            "alignat"
        } else {
            "align"
        }),
        max_num_cols: is_split.then_some(2),
        ..ArrayConfig::default()
    };
    let mut array = parse_array(ctx.parser, config, Some(StyleStr::Display))?;

    // Determining number of columns.
    // 1. If the first argument is given, we use it as a number of columns,
    //    and makes sure that each row doesn't exceed that number.
    // 2. Otherwise, just count number of columns = maximum number
    //    of cells in each row ("aligned" mode -- isAligned will be true).
    //
    // At the same time, prepend empty group {} at beginning of every second
    // cell in each row (starting with second cell) so that operators become
    // binary.  This behavior is implemented in amsmath's \start@aligned.
    let mut num_maths = 0.0;
    if let Some(ParseNode::OrdGroup { body, .. }) = args.first() {
        let mut number = String::new();
        for node in body {
            match node {
                ParseNode::TextOrd { text, .. } => number.push_str(text),
                node => return Err(ParseError::expected_node("textord", node)),
            }
        }
        num_maths = if number.is_empty() {
            0.0
        } else {
            number.parse().unwrap_or(f64::NAN)
        };
    }
    let is_aligned = num_maths == 0.0 || num_maths.is_nan();
    let mut num_cols = if is_aligned {
        0
    } else {
        (num_maths * 2.0) as usize
    };
    let ParseNode::Array {
        body,
        cols,
        col_separation_type,
        ..
    } = &mut array
    else {
        unreachable!("parse_array returns an array");
    };
    for row in body.iter_mut() {
        for cell in row.iter_mut().skip(1).step_by(2) {
            // Modify ordgroup node within styling node
            if let ParseNode::Styling { body, .. } = cell {
                if let Some(ParseNode::OrdGroup { body, .. }) = body.first_mut() {
                    let empty_group = ParseNode::OrdGroup {
                        mode: ctx.mode,
                        body: Vec::new(),
                        semisimple: None,
                        loc: None,
                    };
                    body.insert(0, empty_group);
                }
            }
        }
        if is_aligned {
            num_cols = num_cols.max(row.len());
        } else {
            // Case 1
            let cur_maths = row.len() as f64 / 2.0;
            if num_maths < cur_maths {
                return Err(ParseError::msg(format!(
                    "Too many math in a row: expected {num_maths}, but got {cur_maths}"
                )));
            }
        }
    }

    // Adjusting alignment.
    // In aligned mode, we add one \qquad between columns;
    // otherwise we add nothing.
    *cols = Some(
        (0..num_cols)
            .map(|index| {
                let align = if index % 2 == 1 { "l" } else { "r" };
                let is_apart = index > 0 && index % 2 == 0 && is_aligned;
                align_spec(align, Some(if is_apart { 1.0 } else { 0.0 }), Some(0.0))
            })
            .collect(),
    );
    *col_separation_type = Some(SmolStr::new_static(if is_aligned {
        "align"
    } else {
        "alignat"
    }));
    Ok(array)
}

// ── gather, equation ─────────────────────────────────────────────────────

// A gathered environment is like an array environment with one centered
// column, but where rows are considered lines so get \jot line spacing
// and contents are set in \displaystyle.
fn register_gathered(map: &mut HashMap<&'static str, EnvSpec>) {
    define(map, &["gathered", "gather", "gather*"], 0, |ctx, _args| {
        if ctx.env_name != "gathered" {
            validate_ams_environment_context(ctx)?;
        }
        let config = ArrayConfig {
            cols: Some(vec![align_spec("c", None, None)]),
            add_jot: Some(true),
            col_separation_type: Some("gather"),
            auto_tag: get_auto_tag(&ctx.env_name),
            empty_single_row: true,
            ..ArrayConfig::default()
        };
        parse_array(ctx.parser, config, Some(StyleStr::Display))
    });
}

fn register_equation(map: &mut HashMap<&'static str, EnvSpec>) {
    define(map, &["equation", "equation*"], 0, |ctx, _args| {
        validate_ams_environment_context(ctx)?;
        let config = ArrayConfig {
            auto_tag: get_auto_tag(&ctx.env_name),
            empty_single_row: true,
            single_row: true,
            max_num_cols: Some(1),
            ..ArrayConfig::default()
        };
        parse_array(ctx.parser, config, Some(StyleStr::Display))
    });
}

// ── CD ───────────────────────────────────────────────────────────────────

fn register_cd(map: &mut HashMap<&'static str, EnvSpec>) {
    define(map, &["CD"], 0, |ctx, _args| {
        validate_ams_environment_context(ctx)?;
        parse_cd(ctx.parser)
    });
}

/// A cell of a commutative diagram, which is always displaystyle.
fn cd_cell(body: Vec<ParseNode>) -> ParseNode {
    ParseNode::Styling {
        mode: Mode::Math,
        style: StyleStr::Display,
        reset_font: true,
        body,
        loc: None,
    }
}

// Set up an arrow with a label on each side.
fn cd_arrow(
    parser: &mut Parser,
    arrow_char: &str,
    labels: [Vec<ParseNode>; 2],
) -> ParseResult<ParseNode> {
    let [first, second] = labels.map(|body| ParseNode::OrdGroup {
        mode: Mode::Math,
        body,
        semisimple: None,
        loc: None,
    });
    match arrow_char {
        ">" | "<" => {
            let name = if arrow_char == ">" {
                "\\\\cdrightarrow"
            } else {
                "\\\\cdleftarrow"
            };
            parser.call_function(name, vec![first], vec![Some(second)], None, None)
        }
        "A" | "V" => {
            let left_label = parser.call_function("\\\\cdleft", vec![first], vec![], None, None)?;
            let bare_arrow = ParseNode::Atom {
                mode: Mode::Math,
                family: AtomFamily::Rel,
                text: SmolStr::new_static(if arrow_char == "A" {
                    "\\uparrow"
                } else {
                    "\\downarrow"
                }),
                loc: None,
            };
            let sized_arrow =
                parser.call_function("\\Big", vec![bare_arrow], vec![], None, None)?;
            let right_label =
                parser.call_function("\\\\cdright", vec![second], vec![], None, None)?;
            let arrow_group = ParseNode::OrdGroup {
                mode: Mode::Math,
                body: vec![left_label, sized_arrow, right_label],
                semisimple: None,
                loc: None,
            };
            parser.call_function("\\\\cdparent", vec![arrow_group], vec![], None, None)
        }
        "=" => parser.call_function("\\\\cdlongequal", vec![], vec![], None, None),
        "|" => {
            let arrow = ParseNode::TextOrd {
                mode: Mode::Math,
                text: SmolStr::new_static("\\Vert"),
                loc: None,
            };
            parser.call_function("\\Big", vec![arrow], vec![], None, None)
        }
        _ => Ok(ParseNode::TextOrd {
            mode: Mode::Math,
            text: SmolStr::new_static(" "),
            loc: None,
        }),
    }
}

/// Parse a commutative diagram, whose rows are first split at `&` and `\\` and then at the arrows
/// that `@` starts.
fn parse_cd(parser: &mut Parser) -> ParseResult<ParseNode> {
    // Get the array's parse nodes with \\ temporarily mapped to \cr.
    let mut parsed_rows: Vec<Vec<ParseNode>> = Vec::new();
    parser.gullet.macros.begin_group();
    let new_row = MacroDefinition::Text("\\\\\\relax".into());
    parser.gullet.macros.set("\\cr".into(), Some(new_row));
    parser.gullet.macros.begin_group();
    loop {
        // Get the parse nodes for the next row.
        parsed_rows.push(parser.parse_expression(false, Some("\\\\"))?);
        parser.gullet.macros.end_group();
        parser.gullet.macros.begin_group();
        let token = parser.fetch()?;
        match token.text.as_str() {
            "&" | "\\\\" => parser.consume(),
            "\\end" => {
                if parsed_rows.last().is_some_and(Vec::is_empty) {
                    parsed_rows.pop(); // final row ended in \\
                }
                break;
            }
            _ => {
                return Err(ParseError::new(
                    "Expected \\\\ or \\cr or \\end",
                    Some(token),
                ))
            }
        }
    }

    let mut body = Vec::new();
    for (index, nodes) in parsed_rows.into_iter().enumerate() {
        // Start a new row.
        let mut row = Vec::new();
        // Create the first cell.
        let mut cell = Vec::new();
        let mut nodes = nodes.into_iter().peekable();
        while let Some(node) = nodes.next() {
            if !is_start_of_arrow(&node) {
                // If a parseNode is not an arrow, it goes into a cell.
                cell.push(node);
                continue;
            }
            // Parse node j is an "@", the start of an arrow.
            // Before starting on the arrow, push the cell into `row`.
            row.push(cd_cell(std::mem::take(&mut cell)));

            // Now collect parseNodes into an arrow.
            // The character after "@" defines the arrow type.
            let arrow_char = match nodes.next() {
                Some(node) => match node.symbol_text() {
                    Some(text) => SmolStr::new(text),
                    None => return Err(not_a_symbol()),
                },
                None => return Err(not_a_symbol()),
            };
            let mut labels = [Vec::new(), Vec::new()];
            if matches!(arrow_char.as_str(), "<" | ">" | "A" | "V") {
                // Four arrows, `@>>>`, `@<<<`, `@AAA`, and `@VVV`, each take
                // two optional labels. E.g. the right-point arrow syntax is
                // really:  @>{optional label}>{optional label}>
                // Collect parseNodes into labels.
                let missing = || {
                    ParseError::msg(format!(
                        "Missing a {arrow_char} character to complete a CD arrow."
                    ))
                };
                for label in &mut labels {
                    loop {
                        match nodes.next() {
                            Some(node) if is_label_end(&node, &arrow_char) => break,
                            Some(node) if is_start_of_arrow(&node) => return Err(missing()),
                            Some(node) => label.push(node),
                            None => return Err(missing()),
                        }
                    }
                }
            } else if !matches!(arrow_char.as_str(), "=" | "|" | ".") {
                return Err(ParseError::msg("Expected one of \"<>AV=|.\" after @"));
            }

            // Now join the arrow to its labels.
            let arrow = cd_arrow(parser, &arrow_char, labels)?;
            // Wrap the arrow in  \displaystyle
            row.push(cd_cell(vec![arrow]));
        }
        if index % 2 == 0 {
            // Even-numbered rows consist of: cell, arrow, cell, arrow, ... cell
            // The last cell is not yet pushed into `row`, so:
            row.push(cd_cell(cell));
        } else {
            // Odd-numbered rows consist of: vert arrow, empty cell, ... vert arrow
            // Remove the empty cell that was placed at the beginning of `row`.
            if !row.is_empty() {
                row.remove(0);
            }
        }
        body.push(row);
    }
    body.push(Vec::new());

    // End row group
    parser.gullet.macros.end_group();
    // End array group defining \\
    parser.gullet.macros.end_group();

    // define column separation.
    // CD package sets \enskip between columns.
    // So pre and post each get half an \enskip, i.e. 0.25em.
    let column = align_spec("c", Some(0.25), Some(0.25));
    Ok(ParseNode::Array {
        mode: Mode::Math,
        cols: Some(vec![column; body[0].len()]),
        hlines_before_row: vec![Vec::new(); body.len() + 1],
        body,
        arraystretch: 1.0,
        add_jot: Some(true),
        row_gaps: vec![None],
        col_separation_type: Some(SmolStr::new_static("CD")),
        hskip_before_and_after: None,
        tags: None,
        loc: None,
    })
}

fn not_a_symbol() -> ParseError {
    ParseError::internal("Expected node of symbol group type, but got another")
}

fn is_start_of_arrow(node: &ParseNode) -> bool {
    matches!(node, ParseNode::TextOrd { text, .. } if text == "@")
}

fn is_label_end(node: &ParseNode, end_char: &str) -> bool {
    match node {
        ParseNode::MathOrd { text, .. } | ParseNode::Atom { text, .. } => text == end_char,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_as_javascript_does() {
        for (text, number) in [("1.5", 1.5), (" .5em", 0.5), ("-2", -2.0), ("1.2.3", 1.2)] {
            assert_eq!(leading_number(text), Some(number), "{text}");
        }
        assert_eq!(leading_number("a"), None);
    }
}
