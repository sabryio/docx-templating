//! Template context and data lookup.
//!
//! This module will provide the `Context` type for supplying data to templates.

/// Context error type (placeholder for Phase 4).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ContextError {
    /// Placeholder error variant.
    #[error("context error")]
    Placeholder,
}
