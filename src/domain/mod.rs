//! Domain layer.
//!
//! Pure document, template, binding, placement, plan and evaluation rules.
//! Nothing here may touch XML, ZIP, the filesystem or the public API.

pub(crate) mod binding;
pub(crate) mod document;
pub(crate) mod engine;
pub(crate) mod placement;
pub(crate) mod plan;
pub(crate) mod template;
