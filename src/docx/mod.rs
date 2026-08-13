//! DOCX-specific knowledge and conventions.
//!
//! This module encapsulates Word-specific part names, content types,
//! and structural validation rules.

pub mod parts;
pub mod validate;

pub use validate::validate_package;
