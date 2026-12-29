use std::collections::HashMap;

use crate::error::{ParseError, ParseResult};
use crate::functions::{define_function_full, ArgType, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &["\\htmlClass", "\\htmlId", "\\htmlStyle", "\\htmlData"],
        "html",
        2,
        0,
        Some(vec![ArgType::Raw, ArgType::Original]),
        false,
        true,
        true,
        false,
        false,
        handle_html,
    );
}

/// Without `trust` the command is all that shows.
fn handle_html(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    if ctx.func_name == "\\htmlData" {
        if let ParseNode::Raw { string, .. } = &args[0] {
            if let Some(item) = string.split(',').find(|item| !item.contains('=')) {
                return Err(ParseError::msg(format!(
                    "\\htmlData key/value '{item}' missing equals sign"
                )));
            }
        }
    }
    Ok(ctx.parser.format_unsupported_cmd(&ctx.func_name))
}
