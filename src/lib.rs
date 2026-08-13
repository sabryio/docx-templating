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
//! The library is organized into four layers:
//! 1. **Public API** - `Template`, `Context`, `RenderedDocument`
//! 2. **Templating Layer** - Syntax parsing, AST, expression evaluation
//! 3. **DOCX/XML Layer** - XML normalization, placeholder stitching, rewriting
//! 4. **Package Layer** - ZIP/OPC reading, validation, writing
//!
//! ## Example
//!
//! ```rust,ignore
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
//! ```
//!
//! *Note: This example will work once Phase 5 is complete.*
//!
//! ## Status
//!
//! **Current version: 0.0.1 (Phase 0 - Engineering Baseline)**
//!
//! This library is under active development.
//!

#![forbid(unsafe_code)]
#![warn(missing_docs, missing_debug_implementations)]

// Public modules
pub mod error;

// Internal modules (will become public selectively)
mod context;
mod options;
mod rendered;
mod template;

pub mod docx;
pub mod engine;
pub mod package;
pub mod render;
pub mod syntax;
pub mod xml;

// Public re-exports
pub use error::{Error, Result};
// Additional re-exports will be added as types are implemented:
// pub use context::Context;
// pub use options::{TemplateOptions, MissingValuePolicy, LineBreakPolicy};
// pub use rendered::RenderedDocument;
// pub use template::Template;
