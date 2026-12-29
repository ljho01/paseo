use std::collections::HashMap;

use crate::error::ParseResult;
use crate::functions::{define_function_full, size_value, ArgType, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &["\\rule"],
        "rule",
        2,
        1,
        Some(vec![ArgType::Size, ArgType::Size, ArgType::Size]),
        false,
        true,
        true,
        false,
        false,
        handle_rule,
    );
}

fn handle_rule(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let shift = opt_args.into_iter().next().flatten().map(size_value);
    let mut args = args.into_iter().map(size_value);
    let width = args.next().unwrap();
    let height = args.next().unwrap();

    Ok(ParseNode::Rule {
        mode: ctx.parser.mode,
        shift,
        width,
        height,
        loc: None,
    })
}
