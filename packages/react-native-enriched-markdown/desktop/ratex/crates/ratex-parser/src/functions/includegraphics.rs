use std::collections::HashMap;

use crate::error::{ParseError, ParseResult};
use crate::functions::{define_function_full, ArgType, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;
use crate::parser::{is_valid_unit, scan_size};

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    define_function_full(
        map,
        &["\\includegraphics"],
        "includegraphics",
        1,
        1,
        Some(vec![ArgType::Raw, ArgType::Url]),
        false,
        false,
        true,
        false,
        false,
        handle_includegraphics,
    );
}

/// Without `trust` the command is all that shows, once its options are found to be right.
fn handle_includegraphics(
    ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    if let Some(Some(ParseNode::Raw { string, .. })) = opt_args.first() {
        for attribute in string.split(',') {
            let parts: Vec<&str> = attribute.split('=').collect();
            let [key, value] = parts[..] else {
                continue;
            };
            match key.trim() {
                "alt" => {}
                "width" | "height" | "totalheight" => check_size(value.trim())?,
                _ => {
                    return Err(ParseError::msg(format!(
                        "Invalid key: '{key}' in \\includegraphics."
                    )))
                }
            }
        }
    }
    Ok(ctx.parser.format_unsupported_cmd(&ctx.func_name))
}

fn check_size(text: &str) -> ParseResult<()> {
    let number = text.strip_prefix(['-', '+']).unwrap_or(text);
    let number = number.trim_start_matches(' ');
    let is_number = number.contains(|ch: char| ch.is_ascii_digit())
        && number
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
        && number.matches('.').count() <= 1;
    if is_number {
        return Ok(());
    }
    match scan_size(text) {
        None => Err(ParseError::msg(format!(
            "Invalid size: '{text}' in \\includegraphics"
        ))),
        Some((_, unit)) if !is_valid_unit(unit) => Err(ParseError::msg(format!(
            "Invalid unit: '{unit}' in \\includegraphics."
        ))),
        Some(_) => Ok(()),
    }
}
