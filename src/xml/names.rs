//! Word XML namespace constants and element name helpers.
//!
//! Office Open XML uses namespaces for all WordprocessingML elements.
//! This module defines the primary namespace and provides helpers for
//! matching element names in a namespace-aware manner.

/// WordprocessingML namespace URI.
///
/// All core Word elements (`w:p`, `w:r`, `w:t`, etc.) belong to this namespace.
pub const W_NAMESPACE: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// Return `true` if `name` is a WordprocessingML element with local name `local`.
///
/// Office Open XML parsers (like `quick_xml`) may return element names in
/// either qualified form (`w:t`) or expanded form (`{namespace}localname`).
/// This function handles both.
///
/// # Examples
///
/// ```
/// use docx_templater::xml::names::{is_w_element, W_NAMESPACE};
///
/// // Expanded form (as quick_xml::Reader often returns)
/// let expanded = format!("{{{W_NAMESPACE}}}t");
/// assert!(is_w_element(&expanded, "t"));
///
/// // Qualified form
/// assert!(is_w_element("w:t", "t"));
///
/// // Different local name
/// assert!(!is_w_element("w:t", "p"));
/// ```
pub fn is_w_element(name: &str, local: &str) -> bool {
    // Expanded form: {namespace}localname
    if let Some(rest) = name.strip_prefix('{') {
        if let Some((ns, elem)) = rest.split_once('}') {
            return ns == W_NAMESPACE && elem == local;
        }
    }

    // Qualified form: w:localname
    if let Some(elem) = name.strip_prefix("w:") {
        return elem == local;
    }

    // Plain local name (rare, but handle it)
    name == local
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn expanded_form_matches() {
        let name = format!("{{{W_NAMESPACE}}}t");
        assert!(is_w_element(&name, "t"));
    }

    #[test]
    fn expanded_form_rejects_different_local() {
        let name = format!("{{{W_NAMESPACE}}}p");
        assert!(!is_w_element(&name, "t"));
    }

    #[test]
    fn qualified_form_matches() {
        assert!(is_w_element("w:t", "t"));
        assert!(is_w_element("w:p", "p"));
        assert!(is_w_element("w:r", "r"));
    }

    #[test]
    fn qualified_form_rejects_different_local() {
        assert!(!is_w_element("w:t", "p"));
        assert!(!is_w_element("w:p", "r"));
    }

    #[test]
    fn plain_local_name_matches() {
        assert!(is_w_element("t", "t"));
        assert!(is_w_element("p", "p"));
    }

    #[test]
    fn plain_local_name_rejects_different() {
        assert!(!is_w_element("t", "p"));
    }

    #[test]
    fn wrong_namespace_rejects() {
        let name = "{http://example.com/other}t";
        assert!(!is_w_element(name, "t"));
    }

    #[test]
    fn empty_string_rejects() {
        assert!(!is_w_element("", "t"));
    }
}
