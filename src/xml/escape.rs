//! XML escaping utilities.
//!
//! All user-provided text must be escaped before being inserted into XML to
//! prevent malformed documents and injection vulnerabilities.

use quick_xml::escape;

/// Escape text content for safe insertion into XML.
///
/// Replaces XML special characters with their entity references:
/// - `<` → `&lt;`
/// - `>` → `&gt;`
/// - `&` → `&amp;`
///
/// Use this for text that will appear inside `<w:t>` elements or similar.
///
/// # Examples
///
/// ```
/// use docx_templater::xml::escape::escape_text;
///
/// assert_eq!(escape_text("<script>"), "&lt;script&gt;");
/// assert_eq!(escape_text("Ada & Co"), "Ada &amp; Co");
/// assert_eq!(escape_text("plain text"), "plain text");
/// ```
pub fn escape_text(s: &str) -> String {
    escape::escape(s).to_string()
}

/// Escape attribute value for safe insertion into XML attributes.
///
/// In addition to the escaping done by [`escape_text`], this also escapes:
/// - `"` → `&quot;`
/// - `'` → `&apos;`
///
/// Use this for text that will appear inside XML attribute values.
///
/// # Examples
///
/// ```
/// use docx_templater::xml::escape::escape_attribute;
///
/// assert_eq!(escape_attribute(r#"value with "quotes""#), r#"value with &quot;quotes&quot;"#);
/// assert_eq!(escape_attribute("Ada & Co"), "Ada &amp; Co");
/// ```
pub fn escape_attribute(s: &str) -> String {
    // quick_xml::escape::escape handles &, <, >
    // We need to additionally escape " and ' for attribute safety
    let base = escape::escape(s);
    base.replace('"', "&quot;").replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    // ── escape_text ───────────────────────────────────────────────────────────

    #[test]
    fn escape_text_handles_less_than() {
        assert_eq!(escape_text("<script>"), "&lt;script&gt;");
    }

    #[test]
    fn escape_text_handles_ampersand() {
        assert_eq!(escape_text("Ada & Co"), "Ada &amp; Co");
    }

    #[test]
    fn escape_text_handles_greater_than() {
        assert_eq!(escape_text("x > y"), "x &gt; y");
    }

    #[test]
    fn escape_text_leaves_plain_text_unchanged() {
        assert_eq!(escape_text("plain text"), "plain text");
    }

    #[test]
    fn escape_text_handles_multiple_special_chars() {
        assert_eq!(
            escape_text("<tag>value & stuff</tag>"),
            "&lt;tag&gt;value &amp; stuff&lt;/tag&gt;"
        );
    }

    #[test]
    fn escape_text_handles_empty_string() {
        assert_eq!(escape_text(""), "");
    }

    // ── escape_attribute ──────────────────────────────────────────────────────

    #[test]
    fn escape_attribute_handles_double_quotes() {
        assert_eq!(
            escape_attribute(r#"value with "quotes""#),
            r#"value with &quot;quotes&quot;"#
        );
    }

    #[test]
    fn escape_attribute_handles_single_quotes() {
        assert_eq!(
            escape_attribute("value with 'quotes'"),
            "value with &apos;quotes&apos;"
        );
    }

    #[test]
    fn escape_attribute_handles_ampersand() {
        assert_eq!(escape_attribute("Ada & Co"), "Ada &amp; Co");
    }

    #[test]
    fn escape_attribute_handles_less_than_greater_than() {
        assert_eq!(escape_attribute("<value>"), "&lt;value&gt;");
    }

    #[test]
    fn escape_attribute_handles_all_special_chars() {
        assert_eq!(
            escape_attribute(r#"<tag attr="val & 'stuff'"></tag>"#),
            r#"&lt;tag attr=&quot;val &amp; &apos;stuff&apos;&quot;&gt;&lt;/tag&gt;"#
        );
    }

    #[test]
    fn escape_attribute_leaves_plain_text_unchanged() {
        assert_eq!(escape_attribute("plain"), "plain");
    }
}
