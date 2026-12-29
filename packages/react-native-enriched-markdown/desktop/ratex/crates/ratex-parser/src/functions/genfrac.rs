use std::collections::HashMap;

use smol_str::SmolStr;

use crate::error::{ParseError, ParseResult};
use crate::functions::{define_function_full, size_value, ArgType, FunctionContext, FunctionSpec};
use crate::parse_node::{AtomFamily, Measurement, ParseNode, StyleStr};

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    // \frac, \dfrac, \tfrac, \cfrac, \binom, \dbinom, \tbinom
    define_function_full(
        map,
        &[
            "\\cfrac",
            "\\dfrac",
            "\\frac",
            "\\tfrac",
            "\\dbinom",
            "\\binom",
            "\\tbinom",
            "\\\\atopfrac",
            "\\\\bracefrac",
            "\\\\brackfrac",
        ],
        "genfrac",
        2,
        0,
        None,
        true,  // allowed_in_argument
        false, // allowed_in_text
        true,  // allowed_in_math
        false, // infix
        false, // primitive
        handle_genfrac,
    );

    // \genfrac{left}{right}{bar-size}{style}{numer}{denom}
    define_function_full(
        map,
        &["\\genfrac"],
        "genfrac",
        6,
        0,
        Some(vec![
            ArgType::Math,
            ArgType::Math,
            ArgType::Size,
            ArgType::Text,
            ArgType::Math,
            ArgType::Math,
        ]),
        true,
        false,
        true,
        false,
        false,
        handle_genfrac_full,
    );

    // Infix: \over, \choose, \atop, \brace, \brack
    define_function_full(
        map,
        &["\\over", "\\choose", "\\atop", "\\brace", "\\brack"],
        "infix",
        0,
        0,
        None,
        false,
        false,
        true,
        true, // infix
        false,
        handle_infix,
    );

    // \above{size} — infix with bar size
    define_function_full(
        map,
        &["\\above"],
        "infix",
        1,
        0,
        Some(vec![ArgType::Size]),
        false,
        false,
        true,
        true, // infix
        false,
        handle_above_infix,
    );

    // \\abovefrac — internal 3-arg handler for \above
    define_function_full(
        map,
        &["\\\\abovefrac"],
        "genfrac",
        3,
        0,
        Some(vec![ArgType::Math, ArgType::Size, ArgType::Math]),
        false,
        false,
        true,
        false,
        false,
        handle_abovefrac,
    );
}

/// Wrap a fraction in the style its command forces on it.
fn wrap_with_style(frac: ParseNode, style: Option<StyleStr>) -> ParseNode {
    let Some(style) = style else {
        return frac;
    };
    ParseNode::Styling {
        mode: frac.mode(),
        style,
        reset_font: false,
        body: vec![frac],
        loc: None,
    }
}

fn handle_genfrac(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let mut args = args.into_iter().map(Box::new);
    let name = ctx.func_name.as_str();
    let delimiters = match name {
        "\\dbinom" | "\\binom" | "\\tbinom" => Some(("(", ")")),
        "\\\\bracefrac" => Some(("\\{", "\\}")),
        "\\\\brackfrac" => Some(("[", "]")),
        _ => None,
    };
    let continued = name == "\\cfrac";
    let style = if continued || name.starts_with("\\d") {
        Some(StyleStr::Display)
    } else if name.starts_with("\\t") {
        Some(StyleStr::Text)
    } else {
        None
    };
    let frac = ParseNode::GenFrac {
        mode: ctx.parser.mode,
        continued,
        numer: args.next().unwrap(),
        denom: args.next().unwrap(),
        has_bar_line: delimiters.is_none() && name != "\\\\atopfrac",
        left_delim: delimiters.map(|(left, _)| SmolStr::new_static(left)),
        right_delim: delimiters.map(|(_, right)| SmolStr::new_static(right)),
        bar_size: None,
        loc: None,
    };
    Ok(wrap_with_style(frac, style))
}

fn handle_genfrac_full(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let mut args = args.into_iter();
    let left_delim = delimiter(args.next().unwrap(), AtomFamily::Open);
    let right_delim = delimiter(args.next().unwrap(), AtomFamily::Close);
    let Some(ParseNode::Size {
        value, is_blank, ..
    }) = args.next()
    else {
        unreachable!("the argument was parsed as a size");
    };
    // The bar has the default thickness if there is nothing between the braces.
    let bar_size = (!is_blank).then_some(value);

    // Find out if we want displaystyle, textstyle, etc.
    let style = match args.next().unwrap() {
        ParseNode::OrdGroup { body, .. } => match body.into_iter().next() {
            Some(ParseNode::TextOrd { text, .. }) => style_from_number(&text),
            Some(node) => return Err(ParseError::expected_node("textord", &node)),
            None => None,
        },
        _ => unreachable!("the argument was parsed as a group"),
    };

    let frac = ParseNode::GenFrac {
        mode: ctx.parser.mode,
        numer: Box::new(args.next().unwrap()),
        denom: Box::new(args.next().unwrap()),
        continued: false,
        has_bar_line: bar_size.as_ref().is_none_or(|size| size.number > 0.0),
        bar_size,
        left_delim,
        right_delim,
        loc: None,
    };
    Ok(wrap_with_style(frac, style))
}

/// The delimiter in an argument, if it is one for this side.
fn delimiter(arg: ParseNode, side: AtomFamily) -> Option<SmolStr> {
    match ParseNode::normalize_argument(arg) {
        ParseNode::Atom { family, text, .. } if family == side && text != "." => Some(text),
        _ => None,
    }
}

fn style_from_number(text: &str) -> Option<StyleStr> {
    match text {
        "0" => Some(StyleStr::Display),
        "1" => Some(StyleStr::Text),
        "2" => Some(StyleStr::Script),
        "3" => Some(StyleStr::Scriptscript),
        _ => None,
    }
}

fn handle_infix(
    ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let replace_with = match ctx.func_name.as_str() {
        "\\over" => "\\frac",
        "\\choose" => "\\binom",
        "\\atop" => "\\\\atopfrac",
        "\\brace" => "\\\\bracefrac",
        _ => "\\\\brackfrac",
    };
    Ok(infix(ctx, replace_with, None))
}

fn handle_above_infix(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let size = args.into_iter().next().map(size_value);
    Ok(infix(ctx, "\\\\abovefrac", size))
}

fn infix(
    ctx: &FunctionContext,
    replace_with: &'static str,
    size: Option<Measurement>,
) -> ParseNode {
    ParseNode::Infix {
        mode: ctx.parser.mode,
        replace_with: SmolStr::new_static(replace_with),
        size,
        loc: ctx.token.as_ref().map(|token| token.loc.clone()),
    }
}

fn handle_abovefrac(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let mut args = args.into_iter();
    let numer = Box::new(args.next().unwrap());
    let Some(ParseNode::Infix {
        size: Some(bar_size),
        ..
    }) = args.next()
    else {
        unreachable!("the parser passes the \\above that it found");
    };
    Ok(ParseNode::GenFrac {
        mode: ctx.parser.mode,
        numer,
        denom: Box::new(args.next().unwrap()),
        continued: false,
        has_bar_line: bar_size.number > 0.0,
        bar_size: Some(bar_size),
        left_delim: None,
        right_delim: None,
        loc: None,
    })
}
