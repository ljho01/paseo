use std::collections::HashMap;

use crate::error::ParseResult;
use crate::functions::{define_function_full, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

// These functions are not user-accessible: their names start with two backslashes.
pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &["\\\\cdleft", "\\\\cdright"],
        "cdlabel",
        1,
        0,
        None,
        false,
        false,
        true,
        false,
        false,
        handle_cd_label,
    );

    define_function_full(
        map,
        &["\\\\cdparent"],
        "cdlabelparent",
        1,
        0,
        None,
        false,
        false,
        true,
        false,
        false,
        handle_cd_label_parent,
    );
}

fn handle_cd_label(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    Ok(ParseNode::CdLabel {
        mode: ctx.parser.mode,
        side: ctx.func_name["\\\\cd".len()..].into(),
        label: Box::new(args.into_iter().next().unwrap()),
        loc: None,
    })
}

fn handle_cd_label_parent(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    Ok(ParseNode::CdLabelParent {
        mode: ctx.parser.mode,
        fragment: Box::new(args.into_iter().next().unwrap()),
        loc: None,
    })
}
