//! Render plan application to DOCX XML.
//!
//! This module applies render plans to XML, performing loop expansion, text
//! replacement, paragraph/row duplication, and block removal while maintaining
//! DOCX validity.

mod block;
mod inline;
mod loop_renderer;
mod part_renderer;
mod repair;

pub(crate) use part_renderer::render_part;
