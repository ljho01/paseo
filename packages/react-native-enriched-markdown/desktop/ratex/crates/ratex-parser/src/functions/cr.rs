use std::collections::HashMap;

use crate::error::ParseResult;
use crate::functions::{define_function_full, size_value, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    // \DeclareRobustCommand\\{...\@xnewline}
    define_function_full(
        map,
        &["\\\\"],
        "cr",
        0,
        0,
        None,
        false,
        true,
        true,
        false,
        false,
        handle_cr,
    );
}

fn handle_cr(
    ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    // Only parse optional [size] if next token is directly "[" (no space)
    let size = if ctx.parser.gullet.future()?.text == "[" {
        ctx.parser.parse_size_group(true)?
    } else {
        None
    };
    Ok(ParseNode::Cr {
        mode: ctx.parser.mode,
        // LaTeX has no new lines in display mode, KaTeX only in strict mode.
        new_line: true,
        size: size.map(size_value),
        loc: None,
    })
}
