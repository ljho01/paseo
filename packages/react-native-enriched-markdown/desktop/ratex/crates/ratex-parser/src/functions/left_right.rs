use std::collections::HashMap;

use crate::error::{ParseError, ParseResult};
use crate::functions::delimsizing::check_delimiter;
use crate::functions::{define_function_full, FunctionContext, FunctionSpec};
use crate::macro_expander::MacroDefinition;
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &["\\left"],
        "leftright",
        1,
        0,
        None,
        false,
        false,
        true,
        false,
        true, // primitive
        handle_left,
    );

    define_function_full(
        map,
        &["\\right"],
        "leftright-right",
        1,
        0,
        None,
        false,
        false,
        true,
        false,
        true, // primitive
        handle_right,
    );

    define_function_full(
        map,
        &["\\middle"],
        "middle",
        1,
        0,
        None,
        false,
        false,
        true,
        false,
        true, // primitive
        handle_middle,
    );
}

fn handle_left(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let left = check_delimiter(&args[0], &ctx.func_name)?;

    ctx.parser.leftright_depth += 1;
    let body = ctx.parser.parse_expression(false, None)?;
    ctx.parser.leftright_depth -= 1;

    // Expect \right, but don't consume it yet
    ctx.parser.expect("\\right", false)?;
    // Parse \right as a function, which returns a leftright-right node
    let Some(ParseNode::LeftRightRight { delim, color, .. }) =
        ctx.parser.parse_function(None, None)?
    else {
        unreachable!("the function was just seen to be \\right");
    };

    Ok(ParseNode::LeftRight {
        mode: ctx.parser.mode,
        body,
        left,
        right: delim,
        right_color: color,
        loc: None,
    })
}

fn handle_right(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let color = match ctx.parser.gullet.macros.get("\\current@color") {
        Some(MacroDefinition::Text(color)) => Some(color.as_ref().into()),
        Some(_) => {
            return Err(ParseError::msg(
                "\\current@color set to non-string in \\right",
            ))
        }
        None => None,
    };
    Ok(ParseNode::LeftRightRight {
        mode: ctx.parser.mode,
        delim: check_delimiter(&args[0], &ctx.func_name)?,
        color,
        loc: None,
    })
}

fn handle_middle(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let delim = check_delimiter(&args[0], &ctx.func_name)?;
    if ctx.parser.leftright_depth == 0 {
        return Err(ParseError::msg("\\middle without preceding \\left"));
    }
    Ok(ParseNode::Middle {
        mode: ctx.parser.mode,
        delim,
        loc: None,
    })
}
