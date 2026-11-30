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

    /// The part uses an encoding the pipeline does not support.
    #[error("unsupported encoding in part {part}: {encoding}")]
    UnsupportedEncoding {
        /// Part name where error occurred.
        part: String,
        /// The detected encoding label.
        encoding: String,
    },

    /// The part is not well formed.
    #[error("malformed XML in part {part}: {message}")]
    MalformedPart {
        /// Part name where error occurred.
        part: String,
        /// A short description of the problem.
        message: String,
    },

    /// The part has no root element.
    #[error("no root element in part {part}")]
    NoRoot {
        /// Part name where error occurred.
        part: String,
    },

    /// The part has more than one root element.
    #[error("multiple root elements in part {part}")]
    MultipleRoots {
        /// Part name where error occurred.
        part: String,
    },
}

impl From<crate::adapters::docx::ParseError> for XmlError {
    fn from(error: crate::adapters::docx::ParseError) -> Self {
        match error {
            crate::adapters::docx::ParseError::UnsupportedEncoding { part, encoding } => {
                XmlError::UnsupportedEncoding { part, encoding }
            }
            crate::adapters::docx::ParseError::Malformed { part, message } => {
                XmlError::MalformedPart { part, message }
            }
            crate::adapters::docx::ParseError::NoRoot { part } => XmlError::NoRoot { part },
            crate::adapters::docx::ParseError::MultipleRoots { part } => {
                XmlError::MultipleRoots { part }
            }
        }
    }
}
