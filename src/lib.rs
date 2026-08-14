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
//! **Current version: 0.0.1 (Phase 5 - Inline Variable Replacement MVP)**
//!
//! This library is under active development. The MVP supports inline variable
//! replacement. Conditionals and loops are coming in later phases.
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
pub use context::Context;
pub use error::{Error, Result};
pub use options::{LineBreakPolicy, MissingValuePolicy, TemplateOptions};
pub use rendered::RenderedDocument;
pub use template::Template;
