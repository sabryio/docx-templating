//! Template evaluation engine.
//!
//! This module provides expression evaluation, path resolution, scope management,
//! and render plan generation.
//!
//! ## Phase 4-5 Implementation
//!
//! - `Context` path resolution
//! - Truthiness evaluation
//! - Scope stack for loops
//! - `RenderPlan` generation

/// Render error type.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RenderError {
    /// Value is missing for a placeholder.
    #[error("missing value for placeholder: {path}")]
    MissingValue {
        /// Path that could not be resolved.
        path: String,
    },

    /// Expected an iterable value but found something else.
    #[error("expected iterable value at {path}, found {actual}")]
    ExpectedIterable {
        /// Path to the value.
        path: String,
        /// Actual value kind found.
        actual: String, // Will be ValueKind enum in Phase 4
    },

    /// Type mismatch during evaluation.
    #[error("type mismatch at {path}: expected {expected}, found {actual}")]
    TypeMismatch {
        /// Path to the value.
        path: String,
        /// Expected type.
        expected: String,
        /// Actual type found.
        actual: String,
    },

    /// Block placement is not supported in DOCX structure.
    #[error("unsupported block placement: {message}")]
    UnsupportedBlockPlacement {
        /// Description of why placement is unsupported.
        message: String,
    },
}
