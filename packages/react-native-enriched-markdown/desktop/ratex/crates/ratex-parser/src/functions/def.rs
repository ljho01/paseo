use std::collections::HashMap;
use std::rc::Rc;

use ratex_lexer::token::Token;
use smol_str::SmolStr;

use crate::error::{ParseError, ParseResult};
use crate::functions::{define_function_full, FunctionContext, FunctionSpec};
use crate::macro_expander::{MacroDefinition, MacroTokens};
use crate::parse_node::ParseNode;
use crate::parser::Parser;

/// The global version of a command that defines something, or of a prefix to one.
fn global_version(name: &str) -> Option<&'static str> {
    Some(match name {
        "\\global" => "\\global",
        "\\long" | "\\\\globallong" => "\\\\globallong",
        "\\def" | "\\gdef" => "\\gdef",
        "\\edef" | "\\xdef" => "\\xdef",
        "\\let" => "\\\\globallet",
        "\\futurelet" => "\\\\globalfuture",
        _ => return None,
    })
}

/// The name that a token gives to a command, which can be an active character too.
fn control_sequence(token: Token) -> ParseResult<SmolStr> {
    if matches!(
        token.text.as_str(),
        "\\" | "{" | "}" | "$" | "&" | "#" | "^" | "_" | "EOF"
    ) {
        return Err(ParseError::new("Expected a control sequence", Some(&token)));
    }
    Ok(token.text)
}

/// Give a command the present meaning of a token.
fn let_command(parser: &mut Parser, name: SmolStr, mut token: Token, is_global: bool) {
    let macros = &parser.gullet.macros;
    let definition = macros.get(&token.text).unwrap_or_else(|| {
        // don't expand it later even if a macro with the same name is defined
        // e.g., \let\foo=\frac \def\frac{\relax} \frac12
        let unexpandable = !parser.gullet.is_expandable(&token.text);
        token.noexpand = true;
        MacroDefinition::Tokens(Rc::new(MacroTokens {
            tokens: vec![token],
            unexpandable,
            ..MacroTokens::default()
        }))
    });
    define(parser, name, definition, is_global);
}

fn define(parser: &mut Parser, name: SmolStr, definition: MacroDefinition, is_global: bool) {
    let macros = &mut parser.gullet.macros;
    if is_global {
        macros.set_global(name, Some(definition));
    } else {
        macros.set(name, Some(definition));
    }
}

fn internal(ctx: &FunctionContext) -> ParseNode {
    ParseNode::Internal {
        mode: ctx.parser.mode,
        loc: None,
    }
}

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    // \global, \long, \\globallong (prefix commands)
    define_function_full(
        map,
        &["\\global", "\\long", "\\\\globallong"],
        "internal",
        0,
        0,
        None,
        false,
        true,
        true,
        false,
        false,
        handle_prefix,
    );

    // \def, \gdef, \edef, \xdef
    define_function_full(
        map,
        &["\\def", "\\gdef", "\\edef", "\\xdef"],
        "internal",
        0,
        0,
        None,
        false,
        true,
        true,
        false,
        true, // primitive
        handle_def,
    );

    // \let, \\globallet
    define_function_full(
        map,
        &["\\let", "\\\\globallet"],
        "internal",
        0,
        0,
        None,
        false,
        true,
        true,
        false,
        true, // primitive
        handle_let,
    );

    // \futurelet, \\globalfuture
    define_function_full(
        map,
        &["\\futurelet", "\\\\globalfuture"],
        "internal",
        0,
        0,
        None,
        false,
        true,
        true,
        false,
        true, // primitive
        handle_futurelet,
    );
}

fn handle_prefix(
    ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    ctx.parser.consume_spaces()?;
    let mut token = ctx.parser.fetch()?.clone();
    let Some(global) = global_version(&token.text) else {
        return Err(ParseError::new(
            "Invalid token after macro prefix",
            Some(&token),
        ));
    };
    if ctx.func_name != "\\long" {
        token.text = SmolStr::new_static(global);
        ctx.parser.next_token = Some(token);
    }
    ctx.parser.gullet.depth.enter()?;
    let node = ctx.parser.parse_function(None, None)?;
    ctx.parser.gullet.depth.leave();
    Ok(node.unwrap_or_else(|| internal(ctx)))
}

/// \def, \gdef, \edef, \xdef: `<name><parameter text>{<body>}`
fn handle_def(
    ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let gullet = &mut ctx.parser.gullet;
    let name = gullet.pop_token()?;
    let name = control_sequence(name)?;

    let mut delimiters: Vec<Vec<SmolStr>> = vec![Vec::new()];
    let mut insert = None;
    // <parameter text> contains no braces
    while gullet.future()?.text != "{" {
        let mut token = gullet.pop_token()?;
        if token.text == "#" {
            // If the very last character of the <parameter text> is #, so that
            // this # is immediately followed by {, TeX will behave as if the {
            // had been inserted at the right end of both the parameter text
            // and the replacement text.
            if gullet.future()?.text == "{" {
                insert = Some(gullet.future()?.clone());
                last(&mut delimiters).push("{".into());
                break;
            }
            // A parameter, the first appearance of # must be followed by 1,
            // the next by 2, and so on; up to nine #'s are allowed
            token = gullet.pop_token()?;
            let number = match token.text.as_bytes() {
                [digit @ b'1'..=b'9'] => usize::from(digit - b'0'),
                _ => {
                    return Err(ParseError::msg(format!(
                        "Invalid argument number \"{}\"",
                        token.text
                    )))
                }
            };
            if number != delimiters.len() {
                return Err(ParseError::msg(format!(
                    "Argument number \"{number}\" out of order"
                )));
            }
            delimiters.push(Vec::new());
        } else if token.is_eof() {
            return Err(ParseError::msg("Expected a macro definition"));
        } else {
            last(&mut delimiters).push(token.text);
        }
    }

    // replacement text, enclosed in '{' and '}' and properly nested
    let mut tokens = gullet.consume_arg(None)?.tokens;
    if let Some(insert) = insert {
        tokens.insert(0, insert);
    }
    if ctx.func_name == "\\edef" || ctx.func_name == "\\xdef" {
        tokens = gullet.expand_tokens(tokens)?;
        tokens.reverse();
    }
    let body = MacroTokens {
        tokens,
        num_args: delimiters.len() - 1,
        delimiters: Some(delimiters),
        unexpandable: false,
    };
    let is_global = global_version(&ctx.func_name) == Some(ctx.func_name.as_str());
    define(
        ctx.parser,
        name,
        MacroDefinition::Tokens(Rc::new(body)),
        is_global,
    );
    Ok(internal(ctx))
}

fn last(delimiters: &mut [Vec<SmolStr>]) -> &mut Vec<SmolStr> {
    delimiters
        .last_mut()
        .expect("there is one list more than there are parameters")
}

/// \let: `<control sequence><equals><token>`, where the equals sign and one space are optional
fn handle_let(
    ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let gullet = &mut ctx.parser.gullet;
    let name = gullet.pop_token()?;
    let name = control_sequence(name)?;
    gullet.consume_spaces()?;
    let mut token = gullet.pop_token()?;
    if token.text == "=" {
        token = gullet.pop_token()?;
        if token.text == " " {
            token = gullet.pop_token()?;
        }
    }
    let_command(ctx.parser, name, token, ctx.func_name == "\\\\globallet");
    Ok(internal(ctx))
}

/// \futurelet: `<control sequence><token1><token2>`
fn handle_futurelet(
    ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let gullet = &mut ctx.parser.gullet;
    let name = gullet.pop_token()?;
    let name = control_sequence(name)?;
    let middle = gullet.pop_token()?;
    let token = gullet.pop_token()?;
    let is_global = ctx.func_name == "\\\\globalfuture";
    let_command(ctx.parser, name, token.clone(), is_global);
    ctx.parser.gullet.push_token(token);
    ctx.parser.gullet.push_token(middle);
    Ok(internal(ctx))
}
