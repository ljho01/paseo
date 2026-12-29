use ratex_font::symbols::{self, Group};
use ratex_lexer::token::{SourceLocation, Token};
use smol_str::{SmolStr, ToSmolStr};

use crate::error::{ParseError, ParseResult};
use crate::functions::{
    check_mode_compatibility, ArgType, FunctionContext, FunctionSpec, FUNCTIONS,
};
use crate::macro_expander::{MacroExpander, IMPLICIT_COMMANDS};
use crate::parse_node::{AtomFamily, Measurement, Mode, ParseNode, StyleStr};
use crate::unicode_sup_sub::unicode_sub_sup;
use crate::unicode_symbols::UNICODE_SYMBOLS;

/// The color KaTeX shows a formula in that it refuses, and a command that it does not know.
pub const ERROR_COLOR: &str = "#cc0000";

/// Tokens that end an expression.
static END_OF_EXPRESSION: &[&str] = &["}", "\\endgroup", "\\end", "\\right", "&"];

/// The LaTeX parser. Converts a token stream into a ParseNode AST.
///
/// Follows KaTeX's Parser.ts closely with `throwOnError: false`, `trust: false` and
/// `strict: "ignore"`.
pub struct Parser<'a> {
    pub mode: Mode,
    pub gullet: MacroExpander<'a>,
    pub leftright_depth: usize,
    pub display_mode: bool,
    pub(crate) next_token: Option<Token>,
}

impl<'a> Parser<'a> {
    pub fn new(input: &'a str, display_mode: bool) -> Self {
        Self {
            mode: Mode::Math,
            gullet: MacroExpander::new(input, Mode::Math),
            leftright_depth: 0,
            display_mode,
            next_token: None,
        }
    }

    // ── Token management ────────────────────────────────────────────────

    /// Return the current lookahead token (fetching from gullet if needed).
    pub fn fetch(&mut self) -> ParseResult<&Token> {
        let token = match self.next_token.take() {
            Some(token) => token,
            None => self.gullet.expand_next_token()?,
        };
        Ok(self.next_token.insert(token))
    }

    /// Discard the current lookahead token.
    pub fn consume(&mut self) {
        self.next_token = None;
    }

    /// Expect the next token to have the given text, and consume it.
    pub fn expect(&mut self, text: &str, consume: bool) -> ParseResult<()> {
        let token = self.fetch()?;
        if token.text != text {
            return Err(ParseError::new(
                format!("Expected '{}', got '{}'", text, token.text),
                Some(token),
            ));
        }
        if consume {
            self.consume();
        }
        Ok(())
    }

    pub fn consume_spaces(&mut self) -> ParseResult<()> {
        while self.fetch()?.text == " " {
            self.consume();
        }
        Ok(())
    }

    /// Switch between math and text modes.
    pub fn switch_mode(&mut self, new_mode: Mode) {
        self.mode = new_mode;
        self.gullet.switch_mode(new_mode);
    }

    // ── Main parse entry ────────────────────────────────────────────────

    /// Parse the entire input and return the AST.
    pub fn parse(&mut self) -> ParseResult<Vec<ParseNode>> {
        self.gullet.macros.begin_group();
        let result = self.parse_expression(false, None)?;
        self.expect("EOF", true)?;
        self.gullet.macros.end_group();
        Ok(result)
    }

    /// Fully parse a separate sequence of tokens as a separate job.
    /// Tokens should be specified in reverse order, as in a macro definition.
    pub fn subparse(
        &mut self,
        tokens: impl IntoIterator<Item = Token>,
    ) -> ParseResult<Vec<ParseNode>> {
        let old_token = self.next_token.take();
        self.gullet.push_token(Token::new("}", 0, 0));
        self.gullet.push_tokens(tokens);
        let result = self.parse_expression(false, None)?;
        self.expect("}", true)?;
        self.next_token = old_token;
        Ok(result)
    }

    // ── Expression parsing ──────────────────────────────────────────────

    /// Parse an expression: a list of atoms.
    ///
    /// - `break_on_infix`: stop when encountering infix operators (like \over)
    /// - `break_on_token_text`: stop when this specific token is encountered
    pub fn parse_expression(
        &mut self,
        break_on_infix: bool,
        break_on_token_text: Option<&'static str>,
    ) -> ParseResult<Vec<ParseNode>> {
        let mut body = Vec::new();
        loop {
            if self.mode == Mode::Math {
                self.consume_spaces()?;
            }
            let text = self.fetch()?.text.as_str();
            if END_OF_EXPRESSION.contains(&text)
                || break_on_token_text == Some(text)
                || break_on_infix && FUNCTIONS.get(text).is_some_and(|spec| spec.infix)
            {
                break;
            }
            match self.parse_atom(break_on_token_text)? {
                None => break,
                Some(ParseNode::Internal { .. }) => {}
                Some(atom) => body.push(atom),
            }
        }
        if self.mode == Mode::Text {
            form_ligatures(&mut body);
        }
        self.handle_infix_nodes(body)
    }

    /// Rewrite infix operators (e.g., \over → \frac).
    fn handle_infix_nodes(&mut self, mut body: Vec<ParseNode>) -> ParseResult<Vec<ParseNode>> {
        let is_infix = |node: &ParseNode| matches!(node, ParseNode::Infix { .. });
        let Some(over_index) = body.iter().position(is_infix) else {
            return Ok(body);
        };
        if let Some(ParseNode::Infix { loc, .. }) =
            body[over_index + 1..].iter().find(|node| is_infix(node))
        {
            return Err(ParseError {
                loc: loc.clone(),
                ..ParseError::msg("only one infix operator per group")
            });
        }
        let mode = self.mode;
        let to_group = |mut nodes: Vec<ParseNode>| {
            if matches!(&nodes[..], [ParseNode::OrdGroup { .. }]) {
                return nodes.remove(0);
            }
            ParseNode::OrdGroup {
                mode,
                body: nodes,
                semisimple: None,
                loc: None,
            }
        };
        let denominator = to_group(body.split_off(over_index + 1));
        let infix = body.remove(over_index);
        let numerator = to_group(body);
        let ParseNode::Infix { replace_with, .. } = &infix else {
            unreachable!("the node was found by its type");
        };
        let name = replace_with.clone();
        let args = if name == "\\\\abovefrac" {
            vec![numerator, infix, denominator]
        } else {
            vec![numerator, denominator]
        };
        Ok(vec![self.call_function(&name, args, vec![], None, None)?])
    }

    // ── Atom parsing (with superscripts/subscripts) ─────────────────────

    /// Parse a single atom with optional super/subscripts.
    pub fn parse_atom(
        &mut self,
        break_on_token_text: Option<&'static str>,
    ) -> ParseResult<Option<ParseNode>> {
        let mut base = self.parse_group("atom", break_on_token_text)?;
        if matches!(base, Some(ParseNode::Internal { .. })) || self.mode == Mode::Text {
            return Ok(base);
        }

        let mut superscript: Option<ParseNode> = None;
        let mut subscript: Option<ParseNode> = None;
        loop {
            self.consume_spaces()?;
            let token = self.fetch()?;
            match token.text.as_str() {
                "\\limits" | "\\nolimits" => {
                    let is_limits = token.text == "\\limits";
                    match &mut base {
                        Some(ParseNode::Op {
                            limits,
                            always_handle_sup_sub,
                            ..
                        }) => {
                            *limits = is_limits;
                            *always_handle_sup_sub = Some(true);
                        }
                        Some(ParseNode::OperatorName {
                            limits,
                            always_handle_sup_sub,
                            ..
                        }) => {
                            if *always_handle_sup_sub {
                                *limits = is_limits;
                            }
                        }
                        _ => {
                            return Err(ParseError::new(
                                "Limit controls must follow a math operator",
                                Some(token),
                            ))
                        }
                    }
                    self.consume();
                }
                "^" => {
                    if superscript.is_some() {
                        return Err(ParseError::new("Double superscript", Some(token)));
                    }
                    superscript = Some(self.handle_sup_subscript("superscript")?);
                }
                "_" => {
                    if subscript.is_some() {
                        return Err(ParseError::new("Double subscript", Some(token)));
                    }
                    subscript = Some(self.handle_sup_subscript("subscript")?);
                }
                "'" => {
                    if superscript.is_some() {
                        return Err(ParseError::new("Double superscript", Some(token)));
                    }
                    let mut primes = Vec::new();
                    while self.fetch()?.text == "'" {
                        primes.push(ParseNode::TextOrd {
                            mode: self.mode,
                            text: SmolStr::new_static("\\prime"),
                            loc: None,
                        });
                        self.consume();
                    }
                    if self.fetch()?.text == "^" {
                        primes.push(self.handle_sup_subscript("superscript")?);
                    }
                    superscript = Some(ParseNode::OrdGroup {
                        mode: self.mode,
                        body: primes,
                        semisimple: None,
                        loc: None,
                    });
                }
                text => {
                    let Some((first, is_sub)) = sub_or_sup(text) else {
                        break;
                    };
                    // A run of Unicode subscripts or superscripts is one script.
                    let mut tokens = vec![Token::new(first, 0, 0)];
                    self.consume();
                    while let Some((next, _)) =
                        sub_or_sup(&self.fetch()?.text).filter(|next| next.1 == is_sub)
                    {
                        tokens.push(Token::new(next, 0, 0));
                        self.consume();
                    }
                    let group = ParseNode::OrdGroup {
                        mode: Mode::Math,
                        body: self.subparse(tokens.into_iter().rev())?,
                        semisimple: None,
                        loc: None,
                    };
                    if is_sub {
                        subscript = Some(group);
                    } else {
                        superscript = Some(group);
                    }
                }
            }
        }

        if superscript.is_none() && subscript.is_none() {
            return Ok(base);
        }
        Ok(Some(ParseNode::SupSub {
            mode: self.mode,
            base: base.map(Box::new),
            sup: superscript.map(Box::new),
            sub: subscript.map(Box::new),
            loc: None,
        }))
    }

    /// Handle a subscript or superscript.
    fn handle_sup_subscript(&mut self, name: &'static str) -> ParseResult<ParseNode> {
        let symbol = self.fetch()?.clone();
        self.consume();
        self.consume_spaces()?;
        loop {
            match self.parse_group(name, None)? {
                Some(ParseNode::Internal { .. }) => {}
                Some(group) => return Ok(group),
                None => {
                    return Err(ParseError::new(
                        format!("Expected group after '{}'", symbol.text),
                        Some(&symbol),
                    ))
                }
            }
        }
    }

    // ── Group parsing ───────────────────────────────────────────────────

    /// Parse a single token or a braced group. `name` says what the group is for, `atom` for one
    /// that is no argument and no script.
    fn parse_group(
        &mut self,
        name: &str,
        break_on_token_text: Option<&'static str>,
    ) -> ParseResult<Option<ParseNode>> {
        self.gullet.depth.enter()?;
        let first = self.fetch()?.clone();
        let group = if first.text == "{" || first.text == "\\begingroup" {
            self.consume();
            let group_end = if first.text == "{" { "}" } else { "\\endgroup" };
            self.gullet.macros.begin_group();
            let body = self.parse_expression(false, Some(group_end))?;
            let last = self.fetch()?.loc.clone();
            self.expect(group_end, true)?;
            self.gullet.macros.end_group();
            Some(ParseNode::OrdGroup {
                mode: self.mode,
                body,
                semisimple: (first.text == "\\begingroup").then_some(true),
                loc: Some(SourceLocation::range(&first.loc, &last)),
            })
        } else {
            let mut group = self.parse_function(break_on_token_text, Some(name))?;
            if group.is_none() {
                group = self.parse_symbol()?;
            }
            if group.is_none()
                && first.text.starts_with('\\')
                && !IMPLICIT_COMMANDS.contains(&first.text.as_str())
            {
                group = Some(self.format_unsupported_cmd(&first.text));
                self.consume();
            }
            group
        };
        self.gullet.depth.leave();
        Ok(group)
    }

    /// A command that is not known or not allowed, as text in the error color.
    pub fn format_unsupported_cmd(&self, text: &str) -> ParseNode {
        let characters = text.chars().map(|ch| ParseNode::TextOrd {
            mode: Mode::Text,
            text: ch.to_smolstr(),
            loc: None,
        });
        ParseNode::Color {
            mode: self.mode,
            color: SmolStr::new_static(ERROR_COLOR),
            body: vec![ParseNode::Text {
                mode: self.mode,
                body: characters.collect(),
                font: None,
                loc: None,
            }],
            loc: None,
        }
    }

    // ── Function parsing ────────────────────────────────────────────────

    /// Try to parse a function call. Returns None if not a function.
    pub fn parse_function(
        &mut self,
        break_on_token_text: Option<&'static str>,
        name: Option<&str>,
    ) -> ParseResult<Option<ParseNode>> {
        let token = self.fetch()?;
        let Some(spec) = FUNCTIONS.get(token.text.as_str()) else {
            return Ok(None);
        };
        let token = token.clone();
        self.consume();
        if let Some(name) = name.filter(|&name| name != "atom") {
            if !spec.allowed_in_argument {
                return Err(ParseError::new(
                    format!(
                        "Got function '{}' with no arguments as {}",
                        token.text, name
                    ),
                    Some(&token),
                ));
            }
        }
        check_mode_compatibility(spec, self.mode, &token.text, Some(&token))?;
        let (args, opt_args) = self.parse_arguments(&token.text, spec)?;
        let name = token.text.clone();
        self.call_function(&name, args, opt_args, Some(token), break_on_token_text)
            .map(Some)
    }

    /// Call a function handler.
    pub fn call_function(
        &mut self,
        name: &str,
        args: Vec<ParseNode>,
        opt_args: Vec<Option<ParseNode>>,
        token: Option<Token>,
        break_on_token_text: Option<&'static str>,
    ) -> ParseResult<ParseNode> {
        let Some(spec) = FUNCTIONS.get(name) else {
            return Err(ParseError::msg(format!("No function handler for {name}")));
        };
        let mut ctx = FunctionContext {
            func_name: name.into(),
            parser: self,
            token,
            break_on_token_text,
        };
        (spec.handler)(&mut ctx, args, opt_args)
    }

    /// Parse the arguments for a function.
    fn parse_arguments(
        &mut self,
        func: &str,
        spec: &FunctionSpec,
    ) -> ParseResult<(Vec<ParseNode>, Vec<Option<ParseNode>>)> {
        let mut args = Vec::with_capacity(spec.num_args);
        let mut opt_args = Vec::with_capacity(spec.num_optional_args);
        for index in 0..spec.num_optional_args + spec.num_args {
            let is_optional = index < spec.num_optional_args;
            let arg_type = spec.arg_types.as_ref().and_then(|types| types.get(index));
            let arg_type = match arg_type {
                Some(arg_type) => *arg_type,
                None if spec.primitive => ArgType::Primitive,
                // \sqrt expands into primitive if optional argument doesn't exist
                None if spec.node_type == "sqrt" && matches!(opt_args[..], [None]) => {
                    ArgType::Primitive
                }
                None => ArgType::Original,
            };
            let arg = self.parse_group_of_type(func, arg_type, is_optional)?;
            if is_optional {
                opt_args.push(arg);
            } else {
                args.push(arg.ok_or_else(|| {
                    ParseError::msg("Null argument, please report this as a bug")
                })?);
            }
        }
        Ok((args, opt_args))
    }

    // ── Argument parsing ────────────────────────────────────────────────

    /// Parse an argument of a function as its type wants it.
    fn parse_group_of_type(
        &mut self,
        func: &str,
        arg_type: ArgType,
        is_optional: bool,
    ) -> ParseResult<Option<ParseNode>> {
        match arg_type {
            ArgType::Color => self.parse_color_group(is_optional),
            ArgType::Size => self.parse_size_group(is_optional),
            ArgType::Url => self.parse_url_group(is_optional),
            ArgType::Math => self.parse_argument_group(is_optional, Some(Mode::Math)),
            ArgType::Text => self.parse_argument_group(is_optional, Some(Mode::Text)),
            ArgType::HBox => {
                let group = self.parse_argument_group(is_optional, Some(Mode::Text))?;
                Ok(group.map(|group| ParseNode::Styling {
                    mode: group.mode(),
                    style: StyleStr::Text,
                    reset_font: true,
                    body: vec![group],
                    loc: None,
                }))
            }
            ArgType::Raw => {
                let string = self.parse_string_group(is_optional)?;
                Ok(string.map(|token| ParseNode::Raw {
                    mode: Mode::Text,
                    string: token.text,
                    loc: None,
                }))
            }
            ArgType::Primitive => {
                let name = format!("argument to '{func}'");
                let group = self.parse_group(&name, None)?;
                if group.is_none() {
                    let token = self.fetch()?;
                    return Err(ParseError::new(
                        format!("Expected group as {name}"),
                        Some(token),
                    ));
                }
                Ok(group)
            }
            ArgType::Original => self.parse_argument_group(is_optional, None),
        }
    }

    /// Parse an argument as an expression, in a mode of its own if there is one.
    pub fn parse_argument_group(
        &mut self,
        is_optional: bool,
        mode: Option<Mode>,
    ) -> ParseResult<Option<ParseNode>> {
        let Some(argument) = self.gullet.scan_argument(is_optional)? else {
            return Ok(None);
        };
        self.gullet.depth.enter()?;
        let outer_mode = self.mode;
        if let Some(mode) = mode {
            self.switch_mode(mode);
        }
        self.gullet.macros.begin_group();
        let body = self.parse_expression(false, Some("EOF"))?;
        self.expect("EOF", true)?;
        self.gullet.macros.end_group();
        let group = ParseNode::OrdGroup {
            mode: self.mode,
            body,
            semisimple: None,
            loc: Some(argument.loc),
        };
        if mode.is_some() {
            self.switch_mode(outer_mode);
        }
        self.gullet.depth.leave();
        Ok(Some(group))
    }

    /// Parse a group, essentially returning the string formed by the brace-enclosed tokens.
    fn parse_string_group(&mut self, is_optional: bool) -> ParseResult<Option<Token>> {
        let Some(mut argument) = self.gullet.scan_argument(is_optional)? else {
            return Ok(None);
        };
        let mut text = String::new();
        loop {
            let token = self.fetch()?;
            if token.is_eof() {
                break;
            }
            text.push_str(&token.text);
            self.consume();
        }
        self.consume();
        argument.text = text.into();
        Ok(Some(argument))
    }

    /// Parse a color: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rrggbb` or a name.
    fn parse_color_group(&mut self, is_optional: bool) -> ParseResult<Option<ParseNode>> {
        let Some(token) = self.parse_string_group(is_optional)? else {
            return Ok(None);
        };
        let text = token.text.as_str();
        let is_hex = |text: &str| text.bytes().all(|byte| byte.is_ascii_hexdigit());
        let color = if text.len() == 6 && is_hex(text) {
            format!("#{text}").into()
        } else if match text.strip_prefix('#') {
            Some(digits) => matches!(digits.len(), 3 | 4 | 6 | 8) && is_hex(digits),
            None => !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphabetic()),
        } {
            token.text
        } else {
            return Err(ParseError::new(
                format!("Invalid color: '{text}'"),
                Some(&token),
            ));
        };
        Ok(Some(ParseNode::ColorToken {
            mode: self.mode,
            color,
            loc: None,
        }))
    }

    /// Parse a size: a number and a unit.
    pub fn parse_size_group(&mut self, is_optional: bool) -> ParseResult<Option<ParseNode>> {
        self.gullet.consume_spaces()?;
        let token = if !is_optional && self.gullet.future()?.text != "{" {
            Some(self.parse_unbraced_size()?)
        } else {
            self.parse_string_group(is_optional)?
        };
        let Some(mut token) = token else {
            return Ok(None);
        };
        let is_blank = !is_optional && token.text.is_empty();
        if is_blank {
            // Because we've tested for what is !is_optional, this block won't affect \kern,
            // \hspace, etc. It will capture the mandatory arguments to \genfrac.
            token.text = SmolStr::new_static("0pt");
        }
        let Some((number, unit)) = scan_size(&token.text) else {
            return Err(ParseError::new(
                format!("Invalid size: '{}'", token.text),
                Some(&token),
            ));
        };
        if !is_valid_unit(unit) {
            return Err(ParseError::new(
                format!("Invalid unit: '{unit}'"),
                Some(&token),
            ));
        }
        Ok(Some(ParseNode::Size {
            mode: self.mode,
            value: Measurement {
                number,
                unit: unit.into(),
            },
            is_blank,
            loc: None,
        }))
    }

    /// Read a size without braces, as many tokens as can belong to one.
    fn parse_unbraced_size(&mut self) -> ParseResult<Token> {
        let first = self.fetch()?.clone();
        let mut last = first.loc.clone();
        let mut text = String::new();
        loop {
            let token = self.fetch()?;
            if token.is_eof() || !is_start_of_size(&format!("{text}{}", token.text)) {
                break;
            }
            text.push_str(&token.text);
            last = token.loc.clone();
            self.consume();
        }
        if text.is_empty() {
            return Err(ParseError::new(
                format!("Invalid size: '{}'", first.text),
                Some(&first),
            ));
        }
        Ok(Token {
            text: text.into(),
            loc: SourceLocation::range(&first.loc, &last),
            ..first
        })
    }

    /// Parse a URL, in which `%` is no comment and `~` no space.
    fn parse_url_group(&mut self, is_optional: bool) -> ParseResult<Option<ParseNode>> {
        self.gullet.lexer.set_catcode('%', 13);
        self.gullet.lexer.set_catcode('~', 12);
        let token = self.parse_string_group(is_optional)?;
        self.gullet.lexer.set_catcode('%', 14);
        self.gullet.lexer.set_catcode('~', 13);
        Ok(token.map(|token| ParseNode::Url {
            mode: self.mode,
            url: token.text,
            loc: None,
        }))
    }

    // ── Symbol parsing ──────────────────────────────────────────────────

    /// Parse a single symbol.
    fn parse_symbol(&mut self) -> ParseResult<Option<ParseNode>> {
        let nucleus = self.fetch()?.clone();
        let mode = self.mode;
        let loc = Some(nucleus.loc.clone());
        if let Some(verb) = nucleus.text.strip_prefix("\\verb") {
            if verb.starts_with(|ch: char| !ch.is_ascii_alphabetic()) {
                self.consume();
                let (star, verb) = match verb.strip_prefix('*') {
                    Some(verb) => (true, verb),
                    None => (false, verb),
                };
                let mut body = verb.chars();
                body.next();
                body.next_back();
                return Ok(Some(ParseNode::Verb {
                    mode: Mode::Text,
                    body: body.as_str().into(),
                    star,
                    loc: None,
                }));
            }
        }

        // An accented letter counts as the letter with its combining marks, unless there is a
        // symbol for it.
        let font_mode = font_mode(mode);
        let mut text = nucleus.text.clone();
        let first = text.chars().next().unwrap_or_default();
        if let Ok(index) = UNICODE_SYMBOLS.binary_search_by_key(&first, |entry| entry.0) {
            if symbols::get_symbol(first.encode_utf8(&mut [0; 4]), font_mode).is_none() {
                let rest = &text[first.len_utf8()..];
                text = format!("{}{rest}", UNICODE_SYMBOLS[index].1).into();
            }
        }
        let is_mark = |ch: char| ('\u{0300}'..='\u{036F}').contains(&ch);
        let letter = text.trim_end_matches(is_mark);
        let marks = SmolStr::new(&text[letter.len()..]);
        let mut letter = SmolStr::new(letter);
        if !marks.is_empty() {
            match letter.as_str() {
                "i" => letter = SmolStr::new_static("\u{0131}"),
                "j" => letter = SmolStr::new_static("\u{0237}"),
                _ => {}
            }
        }

        let mut symbol = if let Some(info) = symbols::get_symbol(&letter, font_mode) {
            symbol_node(info.group, mode, letter, loc.clone())
        } else if letter.chars().next().is_some_and(|ch| !ch.is_ascii()) {
            ParseNode::TextOrd {
                mode: Mode::Text,
                text: letter,
                loc: loc.clone(),
            }
        } else {
            return Ok(None);
        };
        self.consume();

        self.gullet.depth.ensure(marks.chars().count())?;
        for mark in marks.chars() {
            let Some(label) = unicode_accent(mark, mode) else {
                return Err(ParseError::new(
                    format!("Unknown accent ' {mark}'"),
                    Some(&nucleus),
                ));
            };
            symbol = ParseNode::Accent {
                mode,
                label: SmolStr::new_static(label),
                is_stretchy: Some(false),
                is_shifty: Some(true),
                base: Box::new(symbol),
                loc: loc.clone(),
            };
        }
        Ok(Some(symbol))
    }
}

/// The mode as the symbol table has it.
pub fn font_mode(mode: Mode) -> symbols::Mode {
    match mode {
        Mode::Math => symbols::Mode::Math,
        Mode::Text => symbols::Mode::Text,
    }
}

fn symbol_node(group: Group, mode: Mode, text: SmolStr, loc: Option<SourceLocation>) -> ParseNode {
    let family = match group {
        Group::Bin => AtomFamily::Bin,
        Group::Close => AtomFamily::Close,
        Group::Inner => AtomFamily::Inner,
        Group::Open => AtomFamily::Open,
        Group::Punct => AtomFamily::Punct,
        Group::Rel => AtomFamily::Rel,
        Group::MathOrd => return ParseNode::MathOrd { mode, text, loc },
        Group::TextOrd => return ParseNode::TextOrd { mode, text, loc },
        Group::OpToken => return ParseNode::OpToken { mode, text, loc },
        Group::AccentToken => return ParseNode::AccentToken { mode, text, loc },
        Group::Spacing => return ParseNode::SpacingNode { mode, text, loc },
    };
    ParseNode::Atom {
        mode,
        family,
        text,
        loc,
    }
}

/// The character that a Unicode subscript or superscript stands for, and whether it is a
/// subscript.
fn sub_or_sup(text: &str) -> Option<(&'static str, bool)> {
    let mut chars = text.chars();
    let first = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    unicode_sub_sup(first)
}

/// The accent command for a combining mark.
fn unicode_accent(mark: char, mode: Mode) -> Option<&'static str> {
    let (text, math) = match mark {
        '\u{0301}' => ("\\'", "\\acute"),
        '\u{0300}' => ("\\`", "\\grave"),
        '\u{0308}' => ("\\\"", "\\ddot"),
        '\u{0303}' => ("\\~", "\\tilde"),
        '\u{0304}' => ("\\=", "\\bar"),
        '\u{0306}' => ("\\u", "\\breve"),
        '\u{030C}' => ("\\v", "\\check"),
        '\u{0302}' => ("\\^", "\\hat"),
        '\u{0307}' => ("\\.", "\\dot"),
        '\u{030A}' => ("\\r", "\\mathring"),
        '\u{030B}' => ("\\H", "\\H"),
        '\u{0327}' => ("\\c", "\\c"),
        _ => return None,
    };
    Some(match mode {
        Mode::Math => math,
        Mode::Text => text,
    })
}

/// Combine `--`, `---`, double backticks and double single quotes in text.
fn form_ligatures(group: &mut Vec<ParseNode>) {
    let same = |group: &[ParseNode], text: &str| {
        let is_same =
            |node: &&ParseNode| matches!(node, ParseNode::TextOrd { text: own, .. } if own == text);
        group.iter().take_while(is_same).count()
    };
    let mut kept = 0;
    let mut index = 0;
    while index < group.len() {
        let signs = |sign| same(&group[index..group.len().min(index + 3)], sign);
        let ligature = match (signs("-"), signs("'"), signs("`")) {
            (3, ..) => "---",
            (2, ..) => "--",
            (_, 2.., _) => "''",
            (.., 2..) => "``",
            _ => "",
        };
        if !ligature.is_empty() {
            group[index] = ParseNode::TextOrd {
                mode: Mode::Text,
                text: SmolStr::new_static(ligature),
                loc: None,
            };
        }
        group.swap(kept, index);
        kept += 1;
        index += ligature.len().max(1);
    }
    group.truncate(kept);
}

/// Whether more tokens could make a size of this text:
/// `/^[-+]? *(?:$|\d+|\d+\.\d*|\.\d*) *[a-z]{0,2} *$/`.
fn is_start_of_size(text: &str) -> bool {
    let after_sign = text.strip_prefix(['-', '+']).unwrap_or(text);
    let number = after_sign.trim_start_matches(' ');
    if number.is_empty() {
        return true;
    }
    let digits = number.trim_start_matches(|ch: char| ch.is_ascii_digit());
    let rest = match digits.strip_prefix('.') {
        Some(fraction) => fraction.trim_start_matches(|ch: char| ch.is_ascii_digit()),
        None if digits.len() == number.len() => return false,
        None => digits,
    };
    let unit = rest.trim_matches(' ');
    unit.len() <= 2 && unit.bytes().all(|byte| byte.is_ascii_lowercase())
}

/// The first size in a text: `/([-+]?) *(\d+(?:\.\d*)?|\.\d+) *([a-z]{2})/`.
pub(crate) fn scan_size(text: &str) -> Option<(f64, &str)> {
    let digits = |text: &str| {
        text.bytes()
            .take_while(|byte| byte.is_ascii_digit())
            .count()
    };
    text.char_indices().find_map(|(start, _)| {
        let from_here = &text[start..];
        let is_negative = from_here.starts_with('-');
        let number = from_here
            .strip_prefix(['-', '+'])
            .unwrap_or(from_here)
            .trim_start_matches(' ');
        let whole = digits(number);
        let mut length = whole;
        if number[whole..].starts_with('.') {
            let fraction = digits(&number[whole + 1..]);
            if whole + fraction > 0 {
                length += 1 + fraction;
            }
        }
        if length == 0 {
            return None;
        }
        let unit = number[length..].trim_start_matches(' ').get(..2)?;
        if !unit.bytes().all(|byte| byte.is_ascii_lowercase()) {
            return None;
        }
        let magnitude: f64 = number[..length].parse().ok()?;
        Some((if is_negative { -magnitude } else { magnitude }, unit))
    })
}

pub(crate) fn is_valid_unit(unit: &str) -> bool {
    matches!(
        unit,
        "pt" | "mm"
            | "cm"
            | "in"
            | "bp"
            | "pc"
            | "dd"
            | "cc"
            | "nd"
            | "nc"
            | "sp"
            | "px"
            | "ex"
            | "em"
            | "mu"
    )
}

/// Parse a formula the way KaTeX's parseTree does. A \tag in it ends up around the whole.
pub fn parse_tree(input: &str, display_mode: bool) -> ParseResult<Vec<ParseNode>> {
    let mut parser = Parser::new(input, display_mode);
    let mut tree = parser.parse()?;
    if parser.gullet.macros.has("\\df@tag") {
        if !display_mode {
            return Err(ParseError::msg("\\tag works only in display equations"));
        }
        let tag = parser.subparse([Token::new("\\df@tag", 0, 0)])?;
        tree = vec![ParseNode::Tag {
            mode: Mode::Text,
            body: tree,
            tag,
            loc: None,
        }];
    }
    Ok(tree)
}

/// Convenience function: parse a LaTeX string in display style and return the AST.
pub fn parse(input: &str) -> ParseResult<Vec<ParseNode>> {
    parse_tree(input, true)
}
