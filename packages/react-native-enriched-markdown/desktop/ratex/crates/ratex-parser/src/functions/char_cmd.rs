use std::collections::HashMap;

use smol_str::{SmolStr, ToSmolStr};

use crate::error::{ParseError, ParseResult};
use crate::functions::{define_function_full, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    // \@char is an internal function that takes a grouped decimal argument like {123}
    // and converts into symbol with code 123.
    define_function_full(
        map,
        &["\\@char"],
        "textord",
        1,
        0,
        None,
        false,
        true,
        true,
        false,
        false,
        handle_at_char,
    );
}

fn handle_at_char(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let mut number = String::new();
    for node in ParseNode::ord_argument(args.into_iter().next().unwrap()) {
        match node {
            ParseNode::TextOrd { text, .. } => number.push_str(&text),
            node => return Err(ParseError::expected_node("textord", &node)),
        }
    }
    let digits = number.trim_end_matches(|ch: char| !ch.is_ascii_digit());
    let code: f64 = digits
        .parse()
        .map_err(|_| ParseError::msg(format!("\\@char has non-numeric argument {number}")))?;
    if code >= f64::from(0x10ffff) {
        return Err(ParseError::msg(format!(
            "\\@char with invalid code point {number}"
        )));
    }
    // A lone surrogate has no glyph, as an unknown character has none.
    let text =
        char::from_u32(code as u32).map_or(SmolStr::new_static("\u{FFFD}"), |ch| ch.to_smolstr());
    Ok(ParseNode::TextOrd {
        mode: ctx.parser.mode,
        text,
        loc: None,
    })
}
