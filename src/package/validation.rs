//! Entry-name validation and path-traversal protection.
//!
//! Every part name that enters the library from an external source (ZIP archive,
//! user-supplied string) must pass through [`is_safe_part_name`] before being
//! used further. This ensures higher layers never see hostile paths.

use crate::Result;
use crate::package::PackageError;

/// Return `true` if `name` is a safe DOCX part name.
///
/// A safe name:
/// - Is non-empty
/// - Contains no null bytes
/// - Does not start with `/` or a Windows drive letter (`C:\`)
/// - Does not contain `..` as a path component (traversal attack)
/// - Does not contain a backslash (Windows path separator; OPC uses forward slashes)
///
/// This function is intentionally strict. Part names that fail the check are
/// logged at the call site and surfaced as [`PackageError::UnsupportedEntry`].
pub fn is_safe_part_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }

    // Null bytes are never valid in part names
    if name.contains('\0') {
        return false;
    }

    // Backslashes are Windows path separators; OPC uses forward slashes only
    if name.contains('\\') {
        return false;
    }

    // Absolute paths are not allowed
    if name.starts_with('/') {
        return false;
    }

    // Windows drive-letter prefix (e.g. "C:")
    let mut chars = name.chars();
    if let (Some(c), Some(':')) = (chars.next(), chars.next())
        && c.is_ascii_alphabetic()
    {
        return false;
    }

    // Traverse-component check: reject any segment that is exactly ".."
    for segment in name.split('/') {
        if segment == ".." {
            return false;
        }
    }

    true
}

/// Assert that `name` is a safe part name, returning an error if not.
///
/// Used at every point where an untrusted name enters a `PackageSource` or
/// `PackageWriter` implementation.
pub fn validate_part_name(name: &str) -> Result<()> {
    if is_safe_part_name(name) {
        Ok(())
    } else {
        Err(PackageError::UnsupportedEntry(name.to_owned()).into())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use super::*;

    // ── Safe names ────────────────────────────────────────────────────────────

    #[test]
    fn safe_document() {
        assert!(is_safe_part_name("word/document.xml"));
    }

    #[test]
    fn safe_content_types() {
        assert!(is_safe_part_name("[Content_Types].xml"));
    }

    #[test]
    fn safe_rels() {
        assert!(is_safe_part_name("_rels/.rels"));
    }

    #[test]
    fn safe_header() {
        assert!(is_safe_part_name("word/header1.xml"));
    }

    #[test]
    fn safe_nested() {
        assert!(is_safe_part_name("word/media/image1.png"));
    }

    #[test]
    fn safe_dots_in_filename_only() {
        // "." segments are fine as part of a filename, only ".." is banned
        assert!(is_safe_part_name("word/_rels/document.xml.rels"));
    }

    // ── Unsafe names ─────────────────────────────────────────────────────────

    #[test]
    fn unsafe_empty() {
        assert!(!is_safe_part_name(""));
    }

    #[test]
    fn unsafe_null_byte() {
        assert!(!is_safe_part_name("word/doc\0ument.xml"));
    }

    #[test]
    fn unsafe_absolute_path() {
        assert!(!is_safe_part_name("/etc/passwd"));
    }

    #[test]
    fn unsafe_windows_drive() {
        assert!(!is_safe_part_name("C:\\Windows\\System32\\cmd.exe"));
    }

    #[test]
    fn unsafe_backslash() {
        assert!(!is_safe_part_name("word\\document.xml"));
    }

    #[test]
    fn unsafe_dotdot_simple() {
        assert!(!is_safe_part_name("../etc/passwd"));
    }

    #[test]
    fn unsafe_dotdot_nested() {
        assert!(!is_safe_part_name("word/../../etc/passwd"));
    }

    #[test]
    fn unsafe_dotdot_at_end() {
        assert!(!is_safe_part_name("word/.."));
    }

    #[test]
    fn unsafe_dotdot_only() {
        assert!(!is_safe_part_name(".."));
    }

    // ── validate_part_name ───────────────────────────────────────────────────

    #[test]
    fn validate_ok_for_safe_name() {
        assert!(validate_part_name("word/document.xml").is_ok());
    }

    #[test]
    fn validate_err_for_traversal() {
        let err = validate_part_name("../secret.txt").unwrap_err();
        assert!(err.to_string().contains("unsupported ZIP entry"));
    }

    #[test]
    fn validate_err_for_empty() {
        let err = validate_part_name("").unwrap_err();
        assert!(err.to_string().contains("unsupported ZIP entry"));
    }
}
