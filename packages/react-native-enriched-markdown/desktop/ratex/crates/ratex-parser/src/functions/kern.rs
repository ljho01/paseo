use std::collections::HashMap;

use crate::error::ParseResult;
use crate::functions::{define_function_full, size_value, ArgType, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &["\\kern", "\\mkern", "\\hskip", "\\mskip"],
        "kern",
        1,
        0,
        Some(vec![ArgType::Size]),
        false,
        true,
        true,
        false,
        true, // primitive
        handle_kern,
    );
}

fn handle_kern(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    Ok(ParseNode::Kern {
        mode: ctx.parser.mode,
        dimension: size_value(args.into_iter().next().unwrap()),
        loc: None,
    })
}
