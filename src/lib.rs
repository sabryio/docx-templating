//! # docx-templater
//!
//! A Rust library for generating Microsoft Word documents (`.docx`) from templates
//! with variable placeholders, conditional sections, and loops.
//!
//! ## Features
//!
//! - **Variable replacement**: `{{user.name}}` with nested path support
//! - **Conditionals**: `{% if condition %} ... {% else %} ... {% endif %}`
//! - **Loops**: `{% for item in items %} ... {% endfor %}`
//! - **Multi-part processing**: Headers, footers, footnotes
//! - **Safe XML handling**: Automatic escaping, no injection vulnerabilities
//!
//! ## Architecture
//!
//! The crate is a pipeline with typed boundaries:
//!
//! 1. **Domain** (`domain`) - the lossless document tree, template binding,
//!    placement, resolved plan and evaluator. It never touches XML, ZIP or the
//!    filesystem.
//! 2. **Adapters** (`adapters`) - parse XML into the document model and write it
//!    back, and read and write the DOCX package.
//! 3. **Public API** - `Template`, `Context`, `RenderedDocument`, options and
//!    errors.
//!
//! `tests/architecture.rs` enforces the boundary between the domain and the
//! adapters.
//!
//! ## Example
//!
//! ```rust,no_run
//! use docx_templater::Template;
//! use serde_json::json;
//!
//! let data = json!({
//!     "user": {
//!         "name": "Ada Lovelace"
//!     }
//! });
//!
//! let output = Template::from_path("template.docx")?
//!     .render(data)?;
//!
//! output.write_to_file("output.docx")?;
//! # Ok::<(), docx_templater::Error>(())
//! ```
//!
//! ## Status
//!
//! **Current version: 0.8.0** — Phases 0–10 complete.
//! Variable replacement, conditionals, paragraph loops, table-row loops, and
//! hardening are all production-ready. Phase 9 (multi-part: headers, footers)
//! is in progress.
//!

#![forbid(unsafe_code)]
#![deny(
    missing_docs,
    missing_debug_implementations,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]

// Public modules
pub mod docx;
pub mod error;
pub mod package;

// Pipeline layers. The domain is pure; the adapters translate formats.
mod adapters;
mod api;
mod domain;
mod syntax;

// Public API surface
mod context;
mod options;
mod rendered;
mod template;

// Public re-exports
pub use context::{Context, ContextError};
pub use domain::binding::BindingError;
pub use domain::engine::RenderError;
pub use domain::plan::PlanError;
pub use error::{Error, Result, XmlError};
pub use options::{LineBreakPolicy, MissingValuePolicy, TemplateOptions};
pub use rendered::RenderedDocument;
pub use template::Template;
