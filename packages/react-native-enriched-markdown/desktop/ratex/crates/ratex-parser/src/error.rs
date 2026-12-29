use ratex_lexer::token::{SourceLocation, Token};
use ratex_lexer::UnexpectedCharacter;

use crate::parse_node::ParseNode;

/// Error type for the parser, modeled after KaTeX's ParseError.
#[derive(Debug, Clone)]
pub struct ParseError {
    pub message: String,
    pub loc: Option<SourceLocation>,
    /// KaTeX fails with a plain JavaScript error here. `throwOnError: false` does not cover those,
    /// so its caller sees an exception instead of the formula in the error color.
    pub is_internal: bool,
}

impl ParseError {
    pub fn new(message: impl Into<String>, token: Option<&Token>) -> Self {
        Self {
            message: message.into(),
            loc: token.map(|t| t.loc.clone()),
            is_internal: false,
        }
    }

    pub fn msg(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            loc: None,
            is_internal: false,
        }
    }

    pub fn at(message: impl Into<String>, loc: SourceLocation) -> Self {
        Self {
            message: message.into(),
            loc: Some(loc),
            is_internal: false,
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            is_internal: true,
            ..Self::msg(message)
        }
    }

    pub fn expected_node(expected: &str, node: &ParseNode) -> Self {
        Self::internal(format!(
            "Expected node of type {expected}, but got node of type {}",
            node.type_name()
        ))
    }

    pub fn recursion_limit_exceeded() -> Self {
        Self::internal("Recursion limit exceeded")
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(ref loc) = self.loc {
            write!(f, "ParseError at position {}: {}", loc.start, self.message)
        } else {
            write!(f, "ParseError: {}", self.message)
        }
    }
}

impl std::error::Error for ParseError {}

impl From<UnexpectedCharacter> for ParseError {
    fn from(UnexpectedCharacter { ch, pos }: UnexpectedCharacter) -> Self {
        Self::at(
            format!("Unexpected character: '{ch}'"),
            SourceLocation {
                start: pos,
                end: pos + ch.len_utf8(),
            },
        )
    }
}

pub type ParseResult<T> = Result<T, ParseError>;
