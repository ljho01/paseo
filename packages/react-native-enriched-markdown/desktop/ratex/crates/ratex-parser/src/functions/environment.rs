use std::collections::HashMap;

use smol_str::SmolStr;

use crate::environments::{EnvContext, ENVIRONMENTS};
use crate::error::{ParseError, ParseResult};
use crate::functions::{define_function_full, ArgType, FunctionContext, FunctionSpec};
use crate::parse_node::ParseNode;

pub fn register(map: &mut HashMap<&'static str, FunctionSpec>) {
    // Environment delimiters. HTML/MathML rendering is defined in the corresponding
    // environment definitions.
    define_function_full(
        map,
        &["\\begin", "\\end"],
        "environment",
        1,
        0,
        Some(vec![ArgType::Text]),
        false,
        false,
        true,
        false,
        false,
        handle_begin_end,
    );

    define_function_full(
        map,
        &["\\hline", "\\hdashline"],
        "text",
        0,
        0,
        None,
        false,
        true,
        true,
        false,
        false,
        handle_hline,
    );
}

fn environment_name(name_group: &ParseNode) -> ParseResult<SmolStr> {
    let ParseNode::OrdGroup { body, .. } = name_group else {
        return Err(ParseError::msg("Invalid environment name"));
    };
    body.iter()
        .map(|node| match node {
            ParseNode::TextOrd { text, .. } => Ok(text.as_str()),
            node => Err(ParseError::expected_node("textord", node)),
        })
        .collect()
}

fn handle_begin_end(
    ctx: &mut FunctionContext,
    args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    let name_group = args.into_iter().next().unwrap();
    let env_name = environment_name(&name_group)?;
    if ctx.func_name == "\\end" {
        return Ok(ParseNode::Environment {
            mode: ctx.parser.mode,
            name: env_name,
            name_group: Box::new(name_group),
            loc: None,
        });
    }

    // begin...end is similar to left...right
    let Some(env) = ENVIRONMENTS.get(env_name.as_str()) else {
        return Err(ParseError::msg(format!("No such environment: {env_name}")));
    };
    ctx.parser.gullet.depth.enter()?;
    let mut env_args = Vec::with_capacity(env.num_args);
    for _ in 0..env.num_args {
        env_args.extend(ctx.parser.parse_argument_group(false, None)?);
    }
    let mut env_ctx = EnvContext {
        mode: ctx.parser.mode,
        env_name: env_name.clone(),
        parser: ctx.parser,
    };
    let result = (env.handler)(&mut env_ctx, env_args)?;
    ctx.parser.expect("\\end", false)?;
    let end_token = ctx.parser.fetch()?.clone();
    match ctx.parser.parse_function(None, None)? {
        Some(ParseNode::Environment { name, .. }) if name == env_name => {}
        Some(ParseNode::Environment { name, .. }) => {
            return Err(ParseError::new(
                format!("Mismatch: \\begin{{{env_name}}} matched by \\end{{{name}}}"),
                Some(&end_token),
            ))
        }
        _ => unreachable!("the function was just seen to be \\end"),
    }
    ctx.parser.gullet.depth.leave();
    Ok(result)
}

fn handle_hline(
    ctx: &mut FunctionContext,
    _args: Vec<ParseNode>,
    _opt_args: Vec<Option<ParseNode>>,
) -> ParseResult<ParseNode> {
    Err(ParseError::msg(format!(
        "{} valid only within array environment",
        ctx.func_name
    )))
}
