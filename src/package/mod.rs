//! DOCX package (ZIP/OPC) handling.
//!
//! This module provides abstractions for reading and writing DOCX files as ZIP archives,
//! validating package structure, and protecting against malicious entries.
//!
//! ## Phase 1 Implementation
//!
//! - `PackageSource` trait for reading DOCX packages
//! - `PackageWriter` trait for writing DOCX packages
//! - `ZipPackageSource` and `ZipPackageWriter` implementations
//! - `InMemoryPackageSource` for testing
//! - Path traversal protection and validation

/// Package error type.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PackageError {
    /// Required DOCX part is missing.
    #[error("missing required part: {0}")]
    MissingRequiredPart(String),

    /// ZIP entry name is unsafe or unsupported.
    #[error("unsupported ZIP entry: {0}")]
    UnsupportedEntry(String),

    /// ZIP entry exceeds configured size limit.
    #[error("entry exceeds configured size limit: {0}")]
    EntryTooLarge(String),

    /// ZIP archive is malformed.
    #[error("ZIP archive is malformed")]
    MalformedArchive,
}
