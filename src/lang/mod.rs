//! The NekoMaid language front end: lexer, abstract syntax tree and parser.

use std::fmt;

pub mod ast;
pub(crate) mod lexer;
pub mod parser;

#[cfg(test)]
mod tests;

pub use parser::{parse, parse_expr};

/// A location within a source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Span {
    /// The line number, starting at 1.
    pub line: u32,
    /// The column number, starting at 1.
    pub col: u32,
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

/// An error found while parsing or compiling a NekoMaid file.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{span}: {message}")]
pub struct NekoError {
    /// Where the error occurred.
    pub span: Span,
    /// A description of the error.
    pub message: String,
}

impl NekoError {
    /// Creates a new error.
    pub fn new(span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            message: message.into(),
        }
    }
}
