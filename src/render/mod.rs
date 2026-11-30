//! Render plan application to DOCX XML.
//!
//! This module applies render plans to XML, performing loop expansion, text
//! replacement, paragraph/row duplication, and block removal while maintaining
//! DOCX validity.

// The old pipeline is unused since T009 and is removed in T011.
#![allow(dead_code, unused_imports)]

mod block;
mod inline;
mod loop_renderer;
mod part_renderer;
mod repair;

pub(crate) use part_renderer::render_part;
