use std::collections::HashMap;

use crate::error::{ParseError, ParseResult};
use crate::functions::{define_function_full, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &["\\verb"],
        "verb",
        0,
        0,
        None,
        false,
        true,
        true,
        false,
        false,
        handle_verb,
    );
}

/// \verb and its delimiters are one token, so this only sees a \verb without its end.
fn handle_verb(
    _ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    Err(ParseError::msg(
        "\\verb ended by end of line instead of matching delimiter",
    ))
}
