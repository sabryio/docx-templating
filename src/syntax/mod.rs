//! Template syntax parsing.
//!
//! This module provides lexing and parsing of template syntax into an AST.
//!
//! ## Phase 3 Implementation
//!
//! - Lexer for tokenizing template syntax
//! - Parser for building AST from tokens
//! - AST node types (Variable, If, For, etc.)
//! - Span tracking for error reporting

/// Syntax error type.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SyntaxError {
    /// Placeholder is not closed.
    #[error("unclosed placeholder at {span}")]
    UnclosedPlaceholder {
        /// Location of the unclosed placeholder.
        span: String, // Will be proper Span type in Phase 3
    },

    /// Block tag is not closed.
    #[error("unclosed block at {span}")]
    UnclosedBlock {
        /// Location of the unclosed block.
        span: String,
    },

    /// Unexpected block terminator (e.g., endif without if).
    #[error("unexpected block terminator at {span}")]
    UnexpectedBlockTerminator {
        /// Location of the unexpected terminator.
        span: String,
    },

    /// Expression syntax is invalid.
    #[error("invalid expression at {span}: {message}")]
    InvalidExpression {
        /// Location of the invalid expression.
        span: String,
        /// Description of what's invalid.
        message: String,
    },
}
