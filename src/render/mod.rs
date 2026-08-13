//! Render plan application to DOCX XML.
//!
//! This module applies render plans to XML, performing text replacement,
//! paragraph/row duplication, and block removal while maintaining DOCX validity.
//!
//! Phase 5: Inline replacements are applied directly in template.rs
//! Phase 6+: Paragraph-level conditionals and loops will be implemented here
