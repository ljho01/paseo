use std::collections::HashMap;

use crate::error::ParseResult;
use crate::functions::{define_function_full, ArgType, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &["\\href"],
        "href",
        2,
        0,
        Some(vec![ArgType::Url, ArgType::Original]),
        false,
        true,
        true,
        false,
        false,
        handle_href,
    );
    define_function_full(
        map,
        &["\\url"],
        "href",
        1,
        0,
        Some(vec![ArgType::Url]),
        false,
        true,
        true,
        false,
        false,
        handle_href,
    );
}

/// Without `trust` there are no links: the command is all that shows.
fn handle_href(
    ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    Ok(ctx.parser.format_unsupported_cmd(&ctx.func_name))
}
