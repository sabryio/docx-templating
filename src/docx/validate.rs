//! DOCX package-level validation.
//!
//! Validates that a package contains the minimum set of parts needed for the
//! library to process it. This runs at template-load time (fail-fast behaviour),
//! not during rendering.

use crate::Result;
use crate::docx::parts::REQUIRED_PARTS;
use crate::package::PackageError;

/// Validate that `part_names` contains every required DOCX part.
///
/// Returns `Ok(())` if all required parts are present, or the first
/// [`PackageError::MissingRequiredPart`] encountered otherwise.
///
/// # Examples
///
/// ```rust
/// use docx_templating::docx::validate_package;
///
/// let parts = vec![
///     "[Content_Types].xml".to_owned(),
///     "_rels/.rels".to_owned(),
///     "word/document.xml".to_owned(),
/// ];
/// assert!(validate_package(&parts).is_ok());
/// ```
pub fn validate_package(part_names: &[String]) -> Result<()> {
    for &required in REQUIRED_PARTS {
        if !part_names.iter().any(|n| n == required) {
            return Err(PackageError::MissingRequiredPart(required.to_owned()).into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use super::*;

    fn parts(names: &[&str]) -> Vec<String> {
        names.iter().map(|&s| s.to_owned()).collect()
    }

    fn minimal() -> Vec<String> {
        parts(&["[Content_Types].xml", "_rels/.rels", "word/document.xml"])
    }

    #[test]
    fn minimal_package_is_valid() {
        assert!(validate_package(&minimal()).is_ok());
    }

    #[test]
    fn extra_parts_are_allowed() {
        let mut p = minimal();
        p.push("word/header1.xml".to_owned());
        p.push("word/styles.xml".to_owned());
        p.push("docProps/core.xml".to_owned());
        assert!(validate_package(&p).is_ok());
    }

    #[test]
    fn missing_content_types_is_error() {
        let p = parts(&["_rels/.rels", "word/document.xml"]);
        let err = validate_package(&p).unwrap_err();
        assert!(err.to_string().contains("[Content_Types].xml"));
    }

    #[test]
    fn missing_root_rels_is_error() {
        let p = parts(&["[Content_Types].xml", "word/document.xml"]);
        let err = validate_package(&p).unwrap_err();
        assert!(err.to_string().contains("_rels/.rels"));
    }

    #[test]
    fn missing_document_is_error() {
        let p = parts(&["[Content_Types].xml", "_rels/.rels"]);
        let err = validate_package(&p).unwrap_err();
        assert!(err.to_string().contains("word/document.xml"));
    }

    #[test]
    fn empty_package_is_error() {
        let err = validate_package(&[]).unwrap_err();
        assert!(err.to_string().contains("missing required part"));
    }
}
