//! XML processing utilities for DOCX files.
//!
//! This module provides XML parsing, text extraction, escaping, and rewriting
//! capabilities specific to Word's XML format.
//!
//! ## Phase 2 Implementation
//!
//! - `TextPlane` construction from fragmented XML text nodes
//! - XML escaping utilities
//! - XML rewriting while preserving structure
//! - Whitespace preservation

pub mod escape;
pub mod names;
pub mod normalize;
pub mod paragraph_splitter;
pub mod rewriter;
pub mod text_plane;

// Public re-exports
pub use escape::{escape_attribute, escape_text};
pub use text_plane::{RowBoundary, TextFragment, TextPlane};

/// XML error type.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum XmlError {
    /// XML is malformed.
    #[error("malformed XML in part {part}")]
    Malformed {
        /// Part name where error occurred.
        part: String,
        /// Underlying XML parsing error.
        #[source]
        source: quick_xml::Error,
    },

    /// XML structure is unexpected.
    #[error("unexpected XML structure in part {part}: {message}")]
    UnexpectedStructure {
        /// Part name where error occurred.
        part: String,
        /// Description of what was unexpected.
        message: String,
    },

    /// A text node ID referenced during replacement was not found in the text plane.
    ///
    /// This indicates an internal consistency error: the replacement map was built
    /// from a different text plane than the one passed to the rewriter.
    #[error("text node {node_id} not found in XML text plane (internal consistency error)")]
    NodeNotFound {
        /// The node ID that could not be found.
        node_id: usize,
    },
}
