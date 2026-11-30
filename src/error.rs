//! Error types for the docx-templater library.
//!
//! This module defines the top-level [`enum@Error`] enum and domain-specific error types.

use thiserror::Error;

/// Result type alias for docx-templater operations.
pub type Result<T> = std::result::Result<T, Error>;

/// Top-level error type for docx-templater.
///
/// This enum wraps domain-specific errors and provides automatic conversions
/// via `From` implementations powered by `thiserror`.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum Error {
    /// I/O error (file operations, ZIP reading/writing).
    #[error("I/O error")]
    Io(#[from] std::io::Error),

    /// DOCX package validation or ZIP handling error.
    #[error("invalid DOCX package: {0}")]
    Package(#[from] crate::package::PackageError),

    /// XML processing error.
    #[error("XML processing error: {0}")]
    Xml(#[from] crate::xml::XmlError),

    /// Template syntax error.
    #[error("template syntax error: {0}")]
    Syntax(#[from] crate::syntax::SyntaxError),

    /// Template placement or binding error.
    #[error("template placement error: {0}")]
    Placement(#[from] crate::domain::binding::BindingError),

    /// Render plan error.
    #[error("render plan error: {0}")]
    Plan(#[from] crate::domain::plan::PlanError),

    /// Template rendering error.
    #[error("template rendering error: {0}")]
    Render(#[from] crate::engine::RenderError),

    /// Context data error.
    #[error("invalid template context: {0}")]
    Context(#[from] crate::context::ContextError),
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn test_error_display() {
        let err = Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "file not found",
        ));
        assert_eq!(err.to_string(), "I/O error");
    }

    #[test]
    fn test_result_type_alias() {
        let result: Result<()> = Ok(());
        assert!(result.is_ok());
    }
}
