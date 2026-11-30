//! Template evaluation engine.
//!
//! This module provides expression evaluation, path resolution, scope management,
//! and render plan generation.
//!
//! The render error type now lives in the domain engine so the new pipeline and
//! the legacy one report the same failures. It is re-exported here to keep the
//! existing public path stable.

pub(crate) mod conversion;
pub(crate) mod evaluator;
pub(crate) mod path;
pub(crate) mod plan;
pub(crate) mod truthiness;

pub use crate::domain::engine::RenderError;
pub use evaluator::evaluate_to_plan;
pub use plan::{
    LoopExpansion, LoopIteration, RenderOperation, RenderPlan, TableRowLoopExpansion,
    TextReplacement,
};
