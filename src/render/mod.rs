//! Render plan application to DOCX XML.
//!
//! This module applies render plans to XML, performing text replacement,
//! paragraph/row duplication, and block removal while maintaining DOCX validity.

mod block;
mod inline;
mod part_renderer;

pub(crate) use part_renderer::render_part;
