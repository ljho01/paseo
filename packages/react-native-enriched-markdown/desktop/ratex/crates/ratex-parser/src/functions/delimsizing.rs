use std::collections::HashMap;

use smol_str::SmolStr;

use crate::error::{ParseError, ParseResult};
use crate::functions::{define_function_full, ArgType, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &[
            "\\bigl", "\\Bigl", "\\biggl", "\\Biggl", "\\bigr", "\\Bigr", "\\biggr", "\\Biggr",
            "\\bigm", "\\Bigm", "\\biggm", "\\Biggm", "\\big", "\\Big", "\\bigg", "\\Bigg",
        ],
        "delimsizing",
        1,
        0,
        Some(vec![ArgType::Primitive]),
        false,
        false,
        true,
        false,
        false,
        handle_delimsizing,
    );
}

fn handle_delimsizing(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let delim = check_delimiter(&args[0], &ctx.func_name)?;
    let name = ctx.func_name.as_str();
    let size = match name.trim_end_matches(['l', 'r', 'm']) {
        "\\big" => 1,
        "\\Big" => 2,
        "\\bigg" => 3,
        _ => 4,
    };
    let mclass = match name.as_bytes().last() {
        Some(b'l') => "mopen",
        Some(b'r') => "mclose",
        Some(b'm') => "mrel",
        _ => "mord",
    };

    Ok(ParseNode::DelimSizing {
        mode: ctx.parser.mode,
        size,
        mclass: SmolStr::new_static(mclass),
        delim,
        loc: None,
    })
}

/// The delimiter that a node stands for.
pub(crate) fn check_delimiter(node: &ParseNode, func_name: &str) -> ParseResult<SmolStr> {
    let Some(text) = node.symbol_text() else {
        return Err(ParseError::msg(format!(
            "Invalid delimiter type '{}'",
            node.type_name()
        )));
    };
    if !is_valid_delimiter(text) {
        return Err(ParseError::msg(format!(
            "Invalid delimiter '{text}' after '{func_name}'"
        )));
    }
    Ok(text.into())
}

fn is_valid_delimiter(text: &str) -> bool {
    matches!(
        text,
        "(" | "\\lparen"
            | ")"
            | "\\rparen"
            | "["
            | "\\lbrack"
            | "]"
            | "\\rbrack"
            | "\\{"
            | "\\lbrace"
            | "\\}"
            | "\\rbrace"
            | "\\lfloor"
            | "\\rfloor"
            | "\u{230A}"
            | "\u{230B}"
            | "\\lceil"
            | "\\rceil"
            | "\u{2308}"
            | "\u{2309}"
            | "<"
            | ">"
            | "\\langle"
            | "\u{27E8}"
            | "\\rangle"
            | "\u{27E9}"
            | "\\lt"
            | "\\gt"
            | "\\lvert"
            | "\\rvert"
            | "\\lVert"
            | "\\rVert"
            | "\\lgroup"
            | "\\rgroup"
            | "\u{27EE}"
            | "\u{27EF}"
            | "\\lmoustache"
            | "\\rmoustache"
            | "\u{23B0}"
            | "\u{23B1}"
            | "/"
            | "\\backslash"
            | "|"
            | "\\vert"
            | "\\|"
            | "\\Vert"
            | "\\uparrow"
            | "\\Uparrow"
            | "\\downarrow"
            | "\\Downarrow"
            | "\\updownarrow"
            | "\\Updownarrow"
            | "."
    )
}
