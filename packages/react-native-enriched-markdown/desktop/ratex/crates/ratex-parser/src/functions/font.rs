use std::collections::HashMap;

use crate::error::ParseResult;
use crate::functions::mclass::binrel_class;
use crate::functions::{define_function_full, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &[
            "\\mathrm",
            "\\mathit",
            "\\mathbf",
            "\\mathnormal",
            "\\mathsfit",
            "\\mathbb",
            "\\mathcal",
            "\\mathfrak",
            "\\mathscr",
            "\\mathsf",
            "\\mathtt",
            "\\Bbb",
            "\\bold",
            "\\frak",
        ],
        "font",
        1,
        0,
        None,
        true, // allowed_in_argument
        false,
        true,
        false,
        false,
        handle_font,
    );

    // \boldsymbol and \bm produce mclass nodes
    define_function_full(
        map,
        &["\\boldsymbol", "\\bm"],
        "mclass",
        1,
        0,
        None,
        false,
        false,
        true,
        false,
        false,
        handle_boldsymbol,
    );

    // Old-style font switching commands: \rm, \sf, \tt, \bf, \it, \cal
    define_function_full(
        map,
        &["\\rm", "\\sf", "\\tt", "\\bf", "\\it", "\\cal"],
        "font",
        0,
        0,
        None,
        false,
        true,
        true,
        false,
        false,
        handle_old_font,
    );
}

fn handle_font(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let font = match ctx.func_name.as_str() {
        "\\Bbb" => "mathbb",
        "\\bold" => "mathbf",
        "\\frak" => "mathfrak",
        name => &name[1..],
    };
    Ok(ParseNode::Font {
        mode: ctx.parser.mode,
        font: font.into(),
        body: Box::new(ParseNode::normalize_argument(
            args.into_iter().next().unwrap(),
        )),
        loc: None,
    })
}

fn handle_old_font(
    ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let mode = ctx.parser.mode;
    let body = ctx.parser.parse_expression(true, ctx.break_on_token_text)?;
    Ok(ParseNode::Font {
        mode,
        font: format!("math{}", &ctx.func_name[1..]).into(),
        body: Box::new(ParseNode::OrdGroup {
            mode: ctx.parser.mode,
            body,
            semisimple: None,
            loc: None,
        }),
        loc: None,
    })
}

fn handle_boldsymbol(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let body = args.into_iter().next().unwrap();
    // amsbsy.sty's \boldsymbol uses \binrel spacing to inherit the
    // argument's bin|rel|ord status
    Ok(ParseNode::MClass {
        mode: ctx.parser.mode,
        mclass: binrel_class(&body).into(),
        is_character_box: body.is_character_box(),
        body: vec![ParseNode::Font {
            mode: ctx.parser.mode,
            font: "boldsymbol".into(),
            body: Box::new(body),
            loc: None,
        }],
        loc: None,
    })
}
