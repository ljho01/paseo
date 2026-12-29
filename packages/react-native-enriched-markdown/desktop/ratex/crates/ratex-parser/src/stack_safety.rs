//! Keeps deeply nested formulas from running out of stack.
//!
//! Everything that walks a formula is recursive: the parser, the layout, and dropping the tree. A
//! formula that is nested too deeply is refused before any of them gets there. KaTeX has no limit
//! of its own, so this one is far above what anybody writes.

use crate::error::{ParseError, ParseResult};

/// How deep groups, arguments and macro expansions may be nested.
pub const MAX_DEPTH: usize = 100;

/// How deep the parser is in the formula. An error ends the whole formula, so nothing has to be
/// left on the way out of one.
#[derive(Debug, Default)]
pub struct Depth {
    current: usize,
}

impl Depth {
    pub fn enter(&mut self) -> ParseResult<()> {
        self.ensure(1)?;
        self.current += 1;
        Ok(())
    }

    pub fn leave(&mut self) {
        self.current -= 1;
    }

    /// Whether something with this many levels fits here.
    pub fn ensure(&self, levels: usize) -> ParseResult<()> {
        if self.current + levels > MAX_DEPTH {
            return Err(ParseError::recursion_limit_exceeded());
        }
        Ok(())
    }
}
