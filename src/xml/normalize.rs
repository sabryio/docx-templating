//! XML normalization utilities (Phase 6+ stub).
//!
//! This module will contain whitespace normalization and XML canonicalization
//! utilities for golden test comparisons in Phase 6 and beyond.
//!
//! For Phase 2, this is intentionally left as a stub — normalization is not
//! required for basic TextPlane extraction and rewriting.

/// Normalize whitespace in XML for test comparisons (stub).
///
/// This function is a placeholder for Phase 6+ implementation. Currently returns
/// the input unchanged.
///
/// Future implementation will:
/// - Canonicalize whitespace between elements
/// - Remove insignificant whitespace
/// - Sort attributes alphabetically
/// - Enable byte-for-byte golden test comparisons
#[allow(dead_code)]
pub fn normalize_whitespace(xml: &[u8]) -> Vec<u8> {
    xml.to_vec()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn stub_returns_input_unchanged() {
        let xml = b"<w:p><w:t>text</w:t></w:p>";
        let normalized = normalize_whitespace(xml);
        assert_eq!(normalized, xml);
    }
}
