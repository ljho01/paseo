use std::collections::HashMap;

use crate::error::ParseResult;
use crate::functions::{define_function_full, FunctionContext, FunctionSpec};
use crate::parse_node::{AtomFamily, ParseNode};

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &[
            "\\mathord",
            "\\mathbin",
            "\\mathrel",
            "\\mathopen",
            "\\mathclose",
            "\\mathpunct",
            "\\mathinner",
        ],
        "mclass",
        1,
        0,
        None,
        false,
        false,
        true,
        false,
        true,
        handle_mclass,
    );

    define_function_full(
        map,
        &["\\stackrel", "\\overset", "\\underset"],
        "mclass",
        2,
        0,
        None,
        false,
        false,
        true,
        false,
        false,
        handle_stackrel,
    );

    // \@binrel{x}{body} — infer mbin/mrel/mord from x, wrap body
    define_function_full(
        map,
        &["\\@binrel"],
        "mclass",
        2,
        0,
        None,
        false,
        false,
        true,
        false,
        false,
        handle_binrel,
    );
}

/// The spacing class of a formula part: that of its first atom if it is an operator or a relation.
pub(crate) fn binrel_class(arg: &ParseNode) -> &'static str {
    let atom = match arg {
        ParseNode::OrdGroup { body, .. } => body.first().unwrap_or(arg),
        _ => arg,
    };
    match atom {
        ParseNode::Atom {
            family: AtomFamily::Bin,
            ..
        } => "mbin",
        ParseNode::Atom {
            family: AtomFamily::Rel,
            ..
        } => "mrel",
        _ => "mord",
    }
}

fn handle_mclass(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let body = args.into_iter().next().unwrap();
    Ok(ParseNode::MClass {
        mode: ctx.parser.mode,
        mclass: format!("m{}", &ctx.func_name["\\math".len()..]).into(),
        is_character_box: body.is_character_box(),
        body: ParseNode::ord_argument(body),
        loc: None,
    })
}

fn handle_binrel(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let mut args = args.into_iter();
    let atom = args.next().unwrap();
    let body = args.next().unwrap();
    Ok(ParseNode::MClass {
        mode: ctx.parser.mode,
        mclass: binrel_class(&atom).into(),
        is_character_box: body.is_character_box(),
        body: ParseNode::ord_argument(body),
        loc: None,
    })
}

fn handle_stackrel(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let mut args = args.into_iter();
    let shifted_arg = args.next().unwrap();
    let base_arg = args.next().unwrap();
    let is_stackrel = ctx.func_name == "\\stackrel";
    let mclass = if is_stackrel {
        "mrel"
    } else {
        // LaTeX applies \binrel spacing to \overset and \underset.
        binrel_class(&base_arg)
    };
    let shifted_mode = shifted_arg.mode();
    let shifted = Some(Box::new(shifted_arg));
    let (sup, sub) = if ctx.func_name == "\\underset" {
        (None, shifted)
    } else {
        (shifted, None)
    };

    Ok(ParseNode::MClass {
        mode: ctx.parser.mode,
        mclass: mclass.into(),
        body: vec![ParseNode::SupSub {
            mode: shifted_mode,
            base: Some(Box::new(ParseNode::Op {
                mode: base_arg.mode(),
                limits: true,
                always_handle_sup_sub: Some(true),
                suppress_base_shift: Some(!is_stackrel),
                parent_is_sup_sub: false,
                symbol: false,
                name: None,
                body: Some(ParseNode::ord_argument(base_arg)),
                loc: None,
            })),
            sup,
            sub,
            loc: None,
        }],
        is_character_box: false,
        loc: None,
    })
}
