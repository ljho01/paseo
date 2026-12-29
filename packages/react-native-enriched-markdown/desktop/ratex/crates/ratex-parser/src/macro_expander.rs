use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

use ratex_font::symbols;
use ratex_lexer::token::{SourceLocation, Token};
use ratex_lexer::Lexer;
use smol_str::SmolStr;

use crate::error::{ParseError, ParseResult};
use crate::functions::FUNCTIONS;
use crate::macros_data::MACROS;
use crate::parse_node::Mode;
use crate::stack_safety::Depth;

/// KaTeX's `maxExpand` setting.
pub const MAX_EXPAND: usize = 1000;

/// How many tokens macros may put in with their arguments. KaTeX runs out of stack instead, if an
/// argument doubles with each expansion.
const MAX_TOKENS: usize = 1_000_000;

/// Commands that act like macros but aren't defined as a macro, function, or symbol.
/// Used in `is_defined`.
pub static IMPLICIT_COMMANDS: &[&str] = &["^", "_", "\\limits", "\\nolimits"];

/// Handler type for function-based macros (e.g. \TextOrMath, \@ifnextchar).
pub type MacroFunction = fn(&mut MacroExpander) -> ParseResult<Expansion>;

/// What a macro stands for.
#[derive(Clone)]
pub enum MacroDefinition {
    /// Text to tokenize, with `#1` and so on where the arguments go.
    Text(Cow<'static, str>),
    /// A tokenized body with its parameters.
    Tokens(Rc<MacroTokens>),
    /// A function that reads what it needs from the expander.
    Function(MacroFunction),
    /// `|` or `\|` between \Set and its closing brace.
    Middle(Rc<Middle>, bool),
}

/// The body of a macro that was defined in the formula.
#[derive(Default)]
pub struct MacroTokens {
    /// In stack order: the last token comes first.
    pub tokens: Vec<Token>,
    pub num_args: usize,
    /// The tokens that have to stand before each argument and after the last.
    pub delimiters: Option<Vec<Vec<SmolStr>>>,
    pub unexpandable: bool,
}

/// What a function-based macro expands to.
pub enum Expansion {
    Text(Cow<'static, str>),
    /// In stack order.
    Tokens(Vec<Token>),
}

/// What \Braket and \Set make of `|` and `\|`.
pub struct Middle {
    only_first: bool,
    single: Vec<Token>,
    double: Vec<Token>,
    outer_single: Option<MacroDefinition>,
    outer_double: Option<MacroDefinition>,
}

/// An argument as it was read, in stack order and without its braces.
pub struct Argument {
    pub tokens: Vec<Token>,
    pub start: SourceLocation,
    pub end: SourceLocation,
}

/// The MacroExpander (or "gullet") manages macro expansion.
///
/// It sits between the Lexer (mouth) and the Parser (stomach).
/// Tokens are read from the lexer, pushed onto an internal stack,
/// and macros are expanded until only non-expandable tokens remain.
///
/// Modeled after KaTeX's MacroExpander.ts.
pub struct MacroExpander<'a> {
    pub lexer: Lexer<'a>,
    pub mode: Mode,
    pub macros: MacroNamespace,
    pub depth: Depth,
    stack: Vec<Token>,
    expansion_count: usize,
    token_count: usize,
}

/// KaTeX's Namespace: the built-in macros, what the formula defines on top of them, and what each
/// open group has to put back.
#[derive(Default)]
pub struct MacroNamespace {
    current: HashMap<SmolStr, MacroDefinition>,
    undo_stack: Vec<Vec<(SmolStr, Option<MacroDefinition>)>>,
}

impl MacroNamespace {
    pub fn get(&self, name: &str) -> Option<MacroDefinition> {
        if !self.current.is_empty() {
            if let Some(definition) = self.current.get(name) {
                return Some(definition.clone());
            }
        }
        if let Some(function) = function_macro(name) {
            return Some(MacroDefinition::Function(function));
        }
        let index = MACROS.binary_search_by_key(&name, |entry| entry.0).ok()?;
        Some(MacroDefinition::Text(Cow::Borrowed(MACROS[index].1)))
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// Define a macro until the end of the group, or take the definition away.
    pub fn set(&mut self, name: SmolStr, definition: Option<MacroDefinition>) {
        if let Some(undo) = self.undo_stack.last_mut() {
            if !undo.iter().any(|(known, _)| *known == name) {
                undo.push((name.clone(), self.current.get(&name).cloned()));
            }
        }
        self.put(name, definition);
    }

    /// Define a macro for the rest of the formula, or take the definition away.
    pub fn set_global(&mut self, name: SmolStr, definition: Option<MacroDefinition>) {
        for undo in &mut self.undo_stack {
            undo.retain(|(known, _)| *known != name);
        }
        self.put(name, definition);
    }

    pub fn begin_group(&mut self) {
        self.undo_stack.push(Vec::new());
    }

    pub fn end_group(&mut self) {
        for (name, definition) in self.undo_stack.pop().unwrap_or_default() {
            self.put(name, definition);
        }
    }

    fn put(&mut self, name: SmolStr, definition: Option<MacroDefinition>) {
        match definition {
            Some(definition) => {
                self.current.insert(name, definition);
            }
            None => {
                self.current.remove(&name);
            }
        }
    }
}

impl<'a> MacroExpander<'a> {
    pub fn new(input: &'a str, mode: Mode) -> Self {
        Self {
            lexer: Lexer::new(input),
            mode,
            macros: MacroNamespace::default(),
            depth: Depth::default(),
            stack: Vec::new(),
            expansion_count: 0,
            token_count: 0,
        }
    }

    pub fn switch_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    /// The topmost token, without expanding it.
    pub fn future(&mut self) -> ParseResult<&Token> {
        if self.stack.is_empty() {
            let token = self.lexer.lex()?;
            self.stack.push(token);
        }
        Ok(&self.stack[self.stack.len() - 1])
    }

    pub fn pop_token(&mut self) -> ParseResult<Token> {
        match self.stack.pop() {
            Some(token) => Ok(token),
            None => Ok(self.lexer.lex()?),
        }
    }

    pub fn push_token(&mut self, token: Token) {
        self.stack.push(token);
    }

    /// Append tokens, which are in stack order.
    pub fn push_tokens(&mut self, tokens: impl IntoIterator<Item = Token>) {
        self.stack.extend(tokens);
    }

    /// Find a macro argument without expanding tokens and push it back with an EOF behind it, for
    /// the parser to read as an expression. Nothing for an optional argument that is not there.
    pub fn scan_argument(&mut self, is_optional: bool) -> ParseResult<Option<Token>> {
        let argument = if is_optional {
            self.consume_spaces()?;
            if self.future()?.text != "[" {
                return Ok(None);
            }
            let start = self.pop_token()?.loc;
            Argument {
                start,
                ..self.consume_arg(Some(&["]".into()]))?
            }
        } else {
            self.consume_arg(None)?
        };
        let Argument { tokens, start, end } = argument;
        self.push_token(Token::new("EOF", end.start, end.end));
        self.push_tokens(tokens);
        Ok(Some(Token::new("", start.start, end.end)))
    }

    pub fn consume_spaces(&mut self) -> ParseResult<()> {
        while self.future()?.text == " " {
            self.stack.pop();
        }
        Ok(())
    }

    /// Read an argument: a token, a group, or everything up to the delimiters.
    pub fn consume_arg(&mut self, delimiters: Option<&[SmolStr]>) -> ParseResult<Argument> {
        let delimiters = delimiters.filter(|delimiters| !delimiters.is_empty());
        if delimiters.is_none() {
            self.consume_spaces()?;
        }
        let first = self.future()?;
        let is_group = first.text == "{";
        let start = first.loc.clone();
        let mut tokens = Vec::new();
        let mut depth = 0;
        let mut matched = 0;
        let end = loop {
            let token = self.pop_token()?;
            let end = token.loc.clone();
            if token.text == "{" {
                depth += 1;
            } else if token.text == "}" {
                depth -= 1;
                if depth == -1 {
                    return Err(ParseError::new("Extra }", Some(&token)));
                }
            } else if token.is_eof() {
                let expected = delimiters.map_or("}", |delimiters| delimiters[matched].as_str());
                return Err(ParseError::new(
                    format!(
                        "Unexpected end of input in a macro argument, expected '{}'",
                        expected
                    ),
                    Some(&token),
                ));
            }
            let mut is_complete = false;
            if let Some(delimiters) = delimiters {
                let expected = &delimiters[matched];
                if (depth == 0 || depth == 1 && expected == "{") && token.text == *expected {
                    matched += 1;
                    is_complete = matched == delimiters.len();
                } else {
                    matched = 0;
                }
            }
            tokens.push(token);
            if is_complete {
                tokens.truncate(tokens.len() - matched);
                break end;
            }
            if depth == 0 && delimiters.is_none() {
                break end;
            }
        };
        if is_group && tokens.last().is_some_and(|token| token.text == "}") {
            tokens.pop();
            tokens.remove(0);
        }
        tokens.reverse();
        Ok(Argument { tokens, start, end })
    }

    /// Read the arguments of a macro.
    pub fn consume_args(&mut self, num_args: usize) -> ParseResult<Vec<Vec<Token>>> {
        (0..num_args)
            .map(|_| Ok(self.consume_arg(None)?.tokens))
            .collect()
    }

    /// Read the arguments of a macro and the tokens it was defined to have between them.
    fn consume_delimited_args(
        &mut self,
        num_args: usize,
        delimiters: &[Vec<SmolStr>],
    ) -> ParseResult<Vec<Vec<Token>>> {
        for expected in &delimiters[0] {
            let token = self.pop_token()?;
            if token.text != *expected {
                return Err(ParseError::new(
                    "Use of the macro doesn't match its definition",
                    Some(&token),
                ));
            }
        }
        (0..num_args)
            .map(|index| Ok(self.consume_arg(Some(&delimiters[index + 1]))?.tokens))
            .collect()
    }

    fn count_expansion(&mut self, amount: usize) -> ParseResult<()> {
        self.expansion_count += amount;
        if self.expansion_count > MAX_EXPAND {
            return Err(ParseError::msg(
                "Too many expansions: infinite loop or need to increase maxExpand setting",
            ));
        }
        Ok(())
    }

    /// Expand the topmost token once if it can be, and say whether it could.
    ///
    /// With `expandable_only` a macro that \let made of something that is none stays, and an
    /// undefined command is an error.
    pub fn expand_once(&mut self, expandable_only: bool) -> ParseResult<bool> {
        let top = self.pop_token()?;
        let definition = if top.noexpand {
            None
        } else {
            self.definition_to_expand(&top.text)
        };
        let Some(definition) = definition else {
            if expandable_only && top.text.starts_with('\\') && !self.is_defined(&top.text) {
                return Err(ParseError::msg(format!(
                    "Undefined control sequence: {}",
                    top.text
                )));
            }
            self.push_token(top);
            return Ok(false);
        };
        if let MacroDefinition::Tokens(body) = &definition {
            if expandable_only && body.unexpandable {
                self.push_token(top);
                return Ok(false);
            }
        }
        self.depth.enter()?;
        match definition {
            MacroDefinition::Tokens(body) => {
                self.count_expansion(1)?;
                let args = match &body.delimiters {
                    Some(delimiters) => self.consume_delimited_args(body.num_args, delimiters)?,
                    None => self.consume_args(body.num_args)?,
                };
                self.push_body(&body.tokens, &args)?;
            }
            MacroDefinition::Text(text) => {
                self.count_expansion(1)?;
                self.push_text(&text)?;
            }
            MacroDefinition::Function(function) => {
                let expansion = function(self)?;
                self.count_expansion(1)?;
                match expansion {
                    Expansion::Text(text) => self.push_text(&text)?,
                    Expansion::Tokens(tokens) => self.push_tokens(tokens),
                }
            }
            MacroDefinition::Middle(middle, is_double) => {
                let is_double = self.expand_middle(&middle, is_double)?;
                self.count_expansion(1)?;
                let tokens = if is_double {
                    &middle.double
                } else {
                    &middle.single
                };
                self.push_tokens(tokens.iter().cloned());
            }
        }
        self.depth.leave();
        Ok(true)
    }

    fn definition_to_expand(&self, name: &str) -> Option<MacroDefinition> {
        let definition = self.macros.get(name)?;
        let mut chars = name.chars();
        if let (Some(ch), None) = (chars.next(), chars.next()) {
            let catcode = self.lexer.get_catcode(ch);
            if catcode != 0 && catcode != 13 {
                return None;
            }
        }
        Some(definition)
    }

    fn push_text(&mut self, text: &str) -> ParseResult<()> {
        let mut lexer = Lexer::new(text);
        let mut tokens = Vec::new();
        loop {
            let token = lexer.lex()?;
            if token.is_eof() {
                break;
            }
            tokens.push(token);
        }
        tokens.reverse();
        let args = self.consume_args(parameter_count(text))?;
        self.push_body(&tokens, &args)
    }

    /// Push the body of a macro with its arguments put in.
    fn push_body(&mut self, body: &[Token], args: &[Vec<Token>]) -> ParseResult<()> {
        if args.is_empty() {
            self.push_tokens(body.iter().cloned());
            return Ok(());
        }
        // In reading order: what a # means depends on what follows it.
        let mut parts: Vec<&[Token]> = Vec::new();
        let mut rest = body;
        while let Some(index) = rest.iter().rposition(|token| token.text == "#") {
            parts.push(&rest[index + 1..]);
            let Some((placeholder, before)) = rest[..index].split_last() else {
                return Err(ParseError::new(
                    "Incomplete placeholder at end of macro body",
                    Some(&rest[index]),
                ));
            };
            match placeholder.text.as_bytes() {
                b"#" => parts.push(std::slice::from_ref(placeholder)),
                [digit @ b'1'..=b'9'] => match args.get(usize::from(digit - b'1')) {
                    Some(arg) => parts.push(arg),
                    None => return Err(ParseError::internal("Macro argument is not iterable")),
                },
                _ => {
                    return Err(ParseError::new(
                        "Not a valid argument number",
                        Some(placeholder),
                    ))
                }
            }
            rest = before;
        }
        parts.push(rest);
        self.token_count += parts.iter().map(|part| part.len()).sum::<usize>();
        if self.token_count > MAX_TOKENS {
            return Err(ParseError::internal("Too many tokens"));
        }
        for part in parts.into_iter().rev() {
            self.stack.extend_from_slice(part);
        }
        Ok(())
    }

    /// Recursively expand the topmost token, then return it.
    pub fn expand_next_token(&mut self) -> ParseResult<Token> {
        while self.expand_once(false)? {}
        let mut token = self.pop_token()?;
        if token.treat_as_relax {
            token.text = SmolStr::new_static("\\relax");
        }
        Ok(token)
    }

    /// Fully expand a list of tokens in stack order. The result is in reading order.
    pub fn expand_tokens(&mut self, tokens: Vec<Token>) -> ParseResult<Vec<Token>> {
        let mut output = Vec::new();
        let old_length = self.stack.len();
        self.push_tokens(tokens);
        while self.stack.len() > old_length {
            if !self.expand_once(true)? {
                let mut token = self.pop_token()?;
                if token.treat_as_relax {
                    token.noexpand = false;
                    token.treat_as_relax = false;
                }
                output.push(token);
            }
        }
        self.count_expansion(output.len())?;
        Ok(output)
    }

    /// Fully expand a macro and return its text, or nothing if there is no such macro.
    pub fn expand_macro_as_text(&mut self, name: &str) -> ParseResult<Option<String>> {
        if !self.macros.has(name) {
            return Ok(None);
        }
        let tokens = self.expand_tokens(vec![Token::new(name, 0, 0)])?;
        Ok(Some(
            tokens.iter().map(|token| token.text.as_str()).collect(),
        ))
    }

    /// Whether a command is defined: a macro, a function, a symbol, or a special command.
    pub fn is_defined(&self, name: &str) -> bool {
        self.macros.has(name)
            || FUNCTIONS.contains_key(name)
            || symbols::get_math_symbol(name).is_some()
            || symbols::get_text_symbol(name).is_some()
            || IMPLICIT_COMMANDS.contains(&name)
    }

    /// Whether a command is expandable: a macro, or a function that expands to something in LaTeX.
    pub fn is_expandable(&self, name: &str) -> bool {
        match self.macros.get(name) {
            Some(MacroDefinition::Tokens(body)) => !body.unexpandable,
            Some(_) => true,
            None => FUNCTIONS.get(name).is_some_and(|spec| !spec.primitive),
        }
    }

    /// Say whether `|` stands for the double bar, and leave the rest of \Set its own `|`.
    fn expand_middle(&mut self, middle: &Middle, is_double: bool) -> ParseResult<bool> {
        let has_double = !middle.double.is_empty();
        if middle.only_first {
            self.macros.set("|".into(), middle.outer_single.clone());
            if has_double {
                self.macros.set("\\|".into(), middle.outer_double.clone());
            }
        }
        if !is_double && has_double && self.future()?.text == "|" {
            self.pop_token()?;
            return Ok(true);
        }
        Ok(is_double)
    }
}

/// The highest `n` with `#1` to `#n` in the text of a macro.
fn parameter_count(text: &str) -> usize {
    if !text.contains('#') {
        return 0;
    }
    let text = text.replace("##", "");
    (1..)
        .take_while(|number| text.contains(&format!("#{number}")))
        .count()
}

fn function_macro(name: &str) -> Option<MacroFunction> {
    if !name.starts_with('\\') {
        return None;
    }
    Some(match name {
        "\\noexpand" => |context| {
            let mut token = context.pop_token()?;
            if context.is_expandable(&token.text) {
                token.noexpand = true;
                token.treat_as_relax = true;
            }
            Ok(Expansion::Tokens(vec![token]))
        },
        "\\expandafter" => |context| {
            let token = context.pop_token()?;
            context.expand_once(true)?;
            Ok(Expansion::Tokens(vec![token]))
        },
        "\\@firstoftwo" => |context| {
            let args = context.consume_args(2)?;
            Ok(choose(args, 0))
        },
        "\\@secondoftwo" => |context| {
            let args = context.consume_args(2)?;
            Ok(choose(args, 1))
        },
        "\\@ifnextchar" => |context| {
            let args = context.consume_args(3)?;
            context.consume_spaces()?;
            let next = context.future()?;
            let is_next = matches!(&args[0][..], [token] if token.text == next.text);
            Ok(choose(args, if is_next { 1 } else { 2 }))
        },
        "\\TextOrMath" => |context| {
            let args = context.consume_args(2)?;
            Ok(choose(args, usize::from(context.mode != Mode::Text)))
        },
        "\\char" => character_code,
        "\\newcommand" => |context| new_command(context, false, true, false),
        "\\renewcommand" => |context| new_command(context, true, false, false),
        "\\providecommand" => |context| new_command(context, true, true, true),
        "\\message" | "\\errmessage" => |context| {
            context.consume_args(1)?;
            Ok(Expansion::Text("".into()))
        },
        "\\show" => |context| {
            context.pop_token()?;
            Ok(Expansion::Text("".into()))
        },
        "\\dots" => |context| {
            context.expand_once(false)?;
            let next = &context.future()?.text;
            let dots = match dots_by_token(next) {
                Some(dots) => dots,
                None if next.starts_with("\\not") => "\\dotsb",
                None => match symbols::get_math_symbol(next).map(|symbol| symbol.group) {
                    Some(symbols::Group::Bin | symbols::Group::Rel) => "\\dotsb",
                    _ => "\\dotso",
                },
            };
            Ok(Expansion::Text(dots.into()))
        },
        "\\dotso" => |context| {
            let is_spaced = has_space_after_dots(&context.future()?.text);
            let dots = if is_spaced { "\\ldots\\," } else { "\\ldots" };
            Ok(Expansion::Text(dots.into()))
        },
        "\\dotsc" => |context| {
            let next = &context.future()?.text;
            let is_spaced = has_space_after_dots(next) && next != ",";
            let dots = if is_spaced { "\\ldots\\," } else { "\\ldots" };
            Ok(Expansion::Text(dots.into()))
        },
        "\\cdots" => |context| {
            let is_spaced = has_space_after_dots(&context.future()?.text);
            let dots = if is_spaced { "\\@cdots\\," } else { "\\@cdots" };
            Ok(Expansion::Text(dots.into()))
        },
        "\\tag@literal" => |context| {
            if context.macros.has("\\df@tag") {
                return Err(ParseError::msg("Multiple \\tag"));
            }
            Ok(Expansion::Text("\\gdef\\df@tag{\\text{#1}}".into()))
        },
        "\\bra@ket" => |context| braket(context, false),
        "\\bra@set" => |context| braket(context, true),
        _ => return None,
    })
}

fn choose(mut args: Vec<Vec<Token>>, index: usize) -> Expansion {
    Expansion::Tokens(args.swap_remove(index))
}

/// \char and its notations: decimal, 'octal, "hexadecimal and `character.
fn character_code(context: &mut MacroExpander) -> ParseResult<Expansion> {
    let mut token = context.pop_token()?;
    let base = match token.text.as_str() {
        "'" => 8,
        "\"" => 16,
        "`" => {
            token = context.pop_token()?;
            if token.is_eof() {
                return Err(ParseError::msg("\\char` missing argument"));
            }
            let text = token.text.strip_prefix('\\').unwrap_or(&token.text);
            let code = text.encode_utf16().next().unwrap_or_default();
            return Ok(Expansion::Text(format!("\\@char{{{code}}}").into()));
        }
        _ => 10,
    };
    if base != 10 {
        token = context.pop_token()?;
    }
    let digit = |text: &str| {
        let mut chars = text.chars();
        let digit = chars.next()?.to_digit(base)?;
        chars.next().is_none().then_some(digit)
    };
    let Some(first) = digit(&token.text) else {
        return Err(ParseError::msg(format!(
            "Invalid base-{} digit {}",
            base, token.text
        )));
    };
    let mut number = f64::from(first);
    while let Some(next) = digit(&context.future()?.text) {
        number = number * f64::from(base) + f64::from(next);
        context.pop_token()?;
    }
    Ok(Expansion::Text(format!("\\@char{{{number}}}").into()))
}

/// \newcommand{\macro}[args]{definition} and its relatives.
fn new_command(
    context: &mut MacroExpander,
    exists_ok: bool,
    not_exists_ok: bool,
    skip_if_exists: bool,
) -> ParseResult<Expansion> {
    let mut arg = context.consume_arg(None)?.tokens;
    if arg.len() != 1 {
        return Err(ParseError::msg(
            "\\newcommand's first argument must be a macro name",
        ));
    }
    let name = arg.remove(0).text;
    let exists = context.is_defined(&name);
    if exists && !exists_ok {
        return Err(ParseError::msg(format!(
            "\\newcommand{{{name}}} attempting to redefine {name}; use \\renewcommand"
        )));
    }
    if !exists && !not_exists_ok {
        return Err(ParseError::msg(format!(
            "\\renewcommand{{{name}}} when command {name} does not yet exist; use \\newcommand"
        )));
    }
    let mut num_args = 0;
    arg = context.consume_arg(None)?.tokens;
    if matches!(&arg[..], [token] if token.text == "[") {
        let mut text = String::new();
        loop {
            let token = context.expand_next_token()?;
            if token.text == "]" || token.is_eof() {
                break;
            }
            text.push_str(&token.text);
        }
        num_args = Some(text.trim())
            .filter(|number| number.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|number| number.parse().ok())
            .ok_or_else(|| ParseError::msg(format!("Invalid number of arguments: {text}")))?;
        arg = context.consume_arg(None)?.tokens;
    }
    if !(exists && skip_if_exists) {
        let body = MacroTokens {
            tokens: arg,
            num_args,
            ..MacroTokens::default()
        };
        context
            .macros
            .set(name, Some(MacroDefinition::Tokens(Rc::new(body))));
    }
    Ok(Expansion::Text("".into()))
}

fn braket(context: &mut MacroExpander, only_first: bool) -> ParseResult<Expansion> {
    let left = context.consume_arg(None)?.tokens;
    let single = context.consume_arg(None)?.tokens;
    let double = context.consume_arg(None)?.tokens;
    let right = context.consume_arg(None)?.tokens;
    let has_double = !double.is_empty();
    let middle = Rc::new(Middle {
        only_first,
        single,
        double,
        outer_single: context.macros.get("|"),
        outer_double: context.macros.get("\\|"),
    });
    context.macros.begin_group();
    let definition = MacroDefinition::Middle(middle.clone(), false);
    context.macros.set("|".into(), Some(definition));
    if has_double {
        let definition = MacroDefinition::Middle(middle, true);
        context.macros.set("\\|".into(), Some(definition));
    }
    let arg = context.consume_arg(None)?.tokens;
    let tokens = right.into_iter().chain(arg).chain(left).collect();
    let mut expanded = context.expand_tokens(tokens)?;
    context.macros.end_group();
    expanded.reverse();
    Ok(Expansion::Tokens(expanded))
}

fn dots_by_token(next: &str) -> Option<&'static str> {
    Some(match next {
        "," => "\\dotsc",
        "\\not" | "+" | "=" | "<" | ">" | "-" | "*" | ":" => "\\dotsb",
        "\\DOTSB"
        | "\\coprod"
        | "\\bigvee"
        | "\\bigwedge"
        | "\\biguplus"
        | "\\bigcap"
        | "\\bigcup"
        | "\\prod"
        | "\\sum"
        | "\\bigotimes"
        | "\\bigoplus"
        | "\\bigodot"
        | "\\bigsqcup"
        | "\\And"
        | "\\longrightarrow"
        | "\\Longrightarrow"
        | "\\longleftarrow"
        | "\\Longleftarrow"
        | "\\longleftrightarrow"
        | "\\Longleftrightarrow"
        | "\\mapsto"
        | "\\longmapsto"
        | "\\hookrightarrow"
        | "\\doteq" => "\\dotsb",
        "\\mathbin" | "\\mathrel" | "\\relbar" | "\\Relbar" | "\\xrightarrow" | "\\xleftarrow" => {
            "\\dotsb"
        }
        "\\DOTSI" | "\\int" | "\\oint" | "\\iint" | "\\iiint" | "\\iiiint" | "\\idotsint" => {
            "\\dotsi"
        }
        "\\DOTSX" => "\\dotsx",
        _ => return None,
    })
}

fn has_space_after_dots(next: &str) -> bool {
    matches!(
        next,
        ")" | "]"
            | "\\rbrack"
            | "\\}"
            | "\\rbrace"
            | "\\rangle"
            | "\\rceil"
            | "\\rfloor"
            | "\\rgroup"
            | "\\rmoustache"
            | "\\right"
            | "\\bigr"
            | "\\biggr"
            | "\\Bigr"
            | "\\Biggr"
            | "$"
            | ";"
            | "."
            | ","
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macros_data::FUNCTION_MACROS;

    #[test]
    fn every_function_macro_of_katex_is_here() {
        for name in FUNCTION_MACROS {
            assert!(function_macro(name).is_some(), "{name}");
        }
    }

    #[test]
    fn groups_put_definitions_back() {
        let text = |text: &'static str| Some(MacroDefinition::Text(text.into()));
        let get = |macros: &MacroNamespace| match macros.get("\\a") {
            Some(MacroDefinition::Text(text)) => text.into_owned(),
            _ => String::new(),
        };
        let mut macros = MacroNamespace::default();
        macros.set("\\a".into(), text("1"));
        macros.begin_group();
        macros.set("\\a".into(), text("2"));
        macros.begin_group();
        macros.set("\\a".into(), text("3"));
        macros.end_group();
        assert_eq!(get(&macros), "2");
        macros.end_group();
        assert_eq!(get(&macros), "1");
        macros.begin_group();
        macros.set("\\a".into(), text("4"));
        macros.set_global("\\a".into(), text("5"));
        macros.end_group();
        assert_eq!(get(&macros), "5");
    }
}
