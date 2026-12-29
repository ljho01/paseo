use std::collections::HashMap;

use crate::error::ParseResult;
use crate::functions::{color_value, define_function_full, ArgType, FunctionContext, FunctionSpec};
use crate::macro_expander::MacroDefinition;
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    // \textcolor{color}{body}
    define_function_full(
        map,
        &["\\textcolor"],
        "color",
        2,
        0,
        Some(vec![ArgType::Color, ArgType::Original]),
        false,
        true, // allowed_in_text
        true,
        false,
        false,
        handle_textcolor,
    );

    // \color{color}, for the rest of the group
    define_function_full(
        map,
        &["\\color"],
        "color",
        1,
        0,
        Some(vec![ArgType::Color]),
        false,
        true,
        true,
        false,
        false,
        handle_color,
    );

    // \colorbox{color}{body}
    define_function_full(
        map,
        &["\\colorbox"],
        "enclose",
        2,
        0,
        Some(vec![ArgType::Color, ArgType::HBox]),
        false,
        true,
        true,
        false,
        false,
        handle_colorbox,
    );

    // \fcolorbox{bordercolor}{bgcolor}{body}
    define_function_full(
        map,
        &["\\fcolorbox"],
        "enclose",
        3,
        0,
        Some(vec![ArgType::Color, ArgType::Color, ArgType::HBox]),
        false,
        true,
        true,
        false,
        false,
        handle_fcolorbox,
    );
}

fn handle_textcolor(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let mut args = args.into_iter();
    Ok(ParseNode::Color {
        mode: ctx.parser.mode,
        color: color_value(args.next().unwrap()),
        body: ParseNode::ord_argument(args.next().unwrap()),
        loc: None,
    })
}

fn handle_color(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let color = color_value(args.into_iter().next().unwrap());
    // \right has the color that was current where its group ends.
    ctx.parser.gullet.macros.set(
        "\\current@color".into(),
        Some(MacroDefinition::Text(color.to_string().into())),
    );
    let body = ctx.parser.parse_expression(true, ctx.break_on_token_text)?;
    Ok(ParseNode::Color {
        mode: ctx.parser.mode,
        color,
        body,
        loc: None,
    })
}

fn handle_colorbox(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let mut args = args.into_iter();
    Ok(ParseNode::Enclose {
        mode: ctx.parser.mode,
        label: ctx.func_name.clone(),
        background_color: args.next().map(color_value),
        border_color: None,
        body: Box::new(args.next().unwrap()),
        loc: None,
    })
}

fn handle_fcolorbox(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let mut args = args.into_iter();
    Ok(ParseNode::Enclose {
        mode: ctx.parser.mode,
        label: ctx.func_name.clone(),
        border_color: args.next().map(color_value),
        background_color: args.next().map(color_value),
        body: Box::new(args.next().unwrap()),
        loc: None,
    })
}
