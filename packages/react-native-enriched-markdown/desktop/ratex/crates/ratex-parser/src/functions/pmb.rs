use std::collections::HashMap;

use crate::error::ParseResult;
use crate::functions::mclass::binrel_class;
use crate::functions::{define_function_full, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &["\\pmb"],
        "pmb",
        1,
        0,
        None,
        false,
        true,
        true,
        false,
        false,
        handle_pmb,
    );
}

fn handle_pmb(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let body = args.into_iter().next().unwrap();

    Ok(ParseNode::Pmb {
        mode: ctx.parser.mode,
        mclass: binrel_class(&body).into(),
        body: ParseNode::ord_argument(body),
        loc: None,
    })
}
