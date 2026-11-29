//! Template syntax parsing.
//!
//! This module provides parsing of template syntax into an AST using winnow combinators.
//!
//! ## Phase 3 Implementation
//!
//! - Single-pass parser using winnow combinators
//! - AST node types (Variable, If, For, etc.)
//! - Span tracking for error reporting
//!
//! ## Example
//!
//! ```
//! use docx_templater::syntax::parse_template;
//!
//! let ast = parse_template("Hello {{name}}!").unwrap();
//! assert_eq!(ast.len(), 3); // Text, Variable, Text
//! ```

pub mod ast;
pub mod parser;
pub mod span;

pub use ast::{
    CommentNode, Expression, ForNode, IfNode, Node, Path, PathSegment, TextNode, VariableNode,
};
pub use span::Span;

use crate::error::Result;

/// Syntax error type.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SyntaxError {
    /// Placeholder is not closed.
    #[error("unclosed placeholder at {span}")]
    UnclosedPlaceholder {
        /// Location of the unclosed placeholder.
        span: Span,
    },

    /// Block tag is not closed.
    #[error("unclosed block at {span}")]
    UnclosedBlock {
        /// Location of the unclosed block.
        span: Span,
    },

    /// Unexpected block terminator (e.g., endif without if).
    #[error("unexpected block terminator at {span}")]
    UnexpectedBlockTerminator {
        /// Location of the unexpected terminator.
        span: Span,
    },

    /// Expression syntax is invalid.
    #[error("invalid expression at {span}: {message}")]
    InvalidExpression {
        /// Location of the invalid expression.
        span: Span,
        /// Description of what's invalid.
        message: String,
    },

    /// Parse error from winnow.
    #[error("parse error at {span}: {message}")]
    ParseError {
        /// Location of the parse error.
        span: Span,
        /// Error message.
        message: String,
    },
}

/// Parses template syntax from a string into an AST.
///
/// This is the main entry point for Phase 3. The parser operates on plain strings
/// and is independent of DOCX/XML concerns.
///
/// # Errors
///
/// Returns a `SyntaxError` if the template contains invalid syntax:
/// - Unclosed placeholders (`{{` without `}}`)
/// - Unclosed blocks (`{% if %}` without `{% endif %}`)
/// - Mismatched block terminators
/// - Invalid expressions
///
/// # Example
///
/// ```
/// use docx_templater::syntax::parse_template;
///
/// let ast = parse_template("Hello {{user.name}}!").unwrap();
/// # assert_eq!(ast.len(), 3);
/// ```
pub fn parse_template(input: &str) -> Result<Vec<Node>> {
    parser::parse(input)
}

/// Parses a standalone expression such as `user.name` or `not items.0`.
///
/// Used by the binding layer for the condition of an `if` tag and the iterable
/// of a `for` tag.
pub(crate) fn parse_expression(input: &str) -> Result<Expression> {
    parser::parse_expression(input)
}
