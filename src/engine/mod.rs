//! Template evaluation engine.
//!
//! This module provides expression evaluation, path resolution, scope management,
//! and render plan generation.

pub(crate) mod conversion;
pub(crate) mod evaluator;
pub(crate) mod path;
pub(crate) mod plan;
pub(crate) mod truthiness;

pub use evaluator::evaluate_to_plan;
pub use plan::{
    LoopExpansion, LoopIteration, RenderOperation, RenderPlan, TableRowLoopExpansion,
    TextReplacement,
};

/// Render error type.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RenderError {
    /// Value is missing for a placeholder.
    #[error("missing value for placeholder '{path}'{}", .part.as_deref().map(|p| format!(" in {p}")).unwrap_or_default())]
    MissingValue {
        /// Path that could not be resolved.
        path: String,
        /// DOCX part where the error occurred, if known.
        part: Option<String>,
    },

    /// Expected an iterable value but found something else.
    #[error("expected iterable value at '{path}', found {actual}{}", .part.as_deref().map(|p| format!(" in {p}")).unwrap_or_default())]
    ExpectedIterable {
        /// Path to the value.
        path: String,
        /// Actual value kind found.
        actual: String,
        /// DOCX part where the error occurred, if known.
        part: Option<String>,
    },

    /// Type mismatch during path resolution.
    #[error("type mismatch at path '{path}': expected {expected}, found {actual}{}", .part.as_deref().map(|p| format!(" in {p}")).unwrap_or_default())]
    TypeMismatch {
        /// Path being resolved.
        path: String,
        /// Expected type.
        expected: &'static str,
        /// Actual type found.
        actual: &'static str,
        /// DOCX part where the error occurred, if known.
        part: Option<String>,
    },

    /// Current item (`.`) used outside loop context.
    #[error("current item '.' can only be used inside loops")]
    CurrentItemOutsideLoop,

    /// Cannot convert value to text for insertion.
    #[error("cannot convert {value_type} to text")]
    CannotConvertToText {
        /// Type of value that cannot be converted.
        value_type: String,
    },

    /// Block placement is not supported in DOCX structure.
    #[error("unsupported block placement: {message}{}", .part.as_deref().map(|p| format!(" in {p}")).unwrap_or_default())]
    UnsupportedBlockPlacement {
        /// Description of why placement is unsupported.
        message: String,
        /// DOCX part where the error occurred, if known.
        part: Option<String>,
    },
}
