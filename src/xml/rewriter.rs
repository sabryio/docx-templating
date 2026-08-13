//! XML rewriting with node-ID-keyed text replacements.
//!
//! The `XmlRewriter` applies text replacements to DOCX XML while preserving all
//! structure, attributes, and formatting. It uses a two-pass event-replay
//! approach:
//!
//! 1. **Pass 1**: Stream through XML to build a node-ID → event-index map
//! 2. **Pass 2**: Stream again, applying replacements when encountering mapped nodes
//!
//! All replacement text is XML-escaped automatically.

use crate::xml::escape::escape_text;
use crate::xml::names::is_w_element;
use crate::xml::text_plane::XmlNodeId;
use crate::xml::XmlError;
use quick_xml::events::{BytesText, Event};
use quick_xml::{Reader, Writer};
use std::collections::HashMap;

/// Apply text replacements to DOCX XML.
///
/// Given a map of `XmlNodeId` → replacement text, this function rewrites the
/// XML to replace the content of corresponding `<w:t>` elements. All replacement
/// text is XML-escaped automatically.
///
/// If a replacement contains leading or trailing whitespace, the function sets
/// `xml:space="preserve"` on the `<w:t>` element.
///
/// # Arguments
///
/// * `xml` - Original XML bytes
/// * `replacements` - Map from node ID to replacement text
/// * `part` - Part name for error context (e.g., "word/document.xml")
///
/// # Returns
///
/// Modified XML bytes with replacements applied.
///
/// # Errors
///
/// Returns [`XmlError::Malformed`] if the XML is invalid.
///
/// # Example
///
/// ```
/// use docx_templater::xml::rewriter::apply_replacements;
/// use std::collections::HashMap;
///
/// let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
///     <w:r><w:t>old</w:t></w:r>
/// </w:p>"#;
///
/// let mut replacements = HashMap::new();
/// replacements.insert(0, "new".to_string());
///
/// let output = apply_replacements(xml, &replacements, "test").unwrap();
/// let output_str = String::from_utf8(output).unwrap();
/// assert!(output_str.contains("<w:t>new</w:t>"));
/// ```
pub fn apply_replacements(
    xml: &[u8],
    replacements: &HashMap<XmlNodeId, String>,
    part: &str,
) -> crate::Result<Vec<u8>> {
    // Pass 1: Build node-ID index (unused in simplified approach, kept for future optimization)
    let _node_index = build_node_index(xml, part)?;

    // Pass 2: Apply replacements
    rewrite_with_replacements(xml, replacements, part)
}

/// Pass 1: Build a map from node ID → event index.
fn build_node_index(xml: &[u8], part: &str) -> crate::Result<HashMap<XmlNodeId, usize>> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true; // Enforce matching end tags

    let mut index = HashMap::new();
    let mut node_counter = 0usize;
    let mut event_counter = 0usize;
    let mut in_text_node = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "p") {
                    node_counter = 0; // Reset at paragraph boundary
                } else if is_w_element(name_str, "t") {
                    in_text_node = true;
                    index.insert(node_counter, event_counter);
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "t") {
                    in_text_node = false;
                    node_counter += 1;
                }
            }
            Ok(Event::Eof) => {
                // If we hit EOF while inside a text node, the XML is malformed
                if in_text_node {
                    return Err(XmlError::UnexpectedStructure {
                        part: part.to_owned(),
                        message: "Unexpected EOF: unclosed <w:t> element".to_string(),
                    }
                    .into());
                }
                break;
            }
            Err(source) => {
                return Err(XmlError::Malformed {
                    part: part.to_owned(),
                    source,
                }
                .into());
            }
            _ => {}
        }
        event_counter += 1;
        buf.clear();
    }

    Ok(index)
}

/// Pass 2: Rewrite XML with replacements applied.
fn rewrite_with_replacements(
    xml: &[u8],
    replacements: &HashMap<XmlNodeId, String>,
    part: &str,
) -> crate::Result<Vec<u8>> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);

    let mut writer = Writer::new(Vec::new());
    let mut node_counter = 0usize;
    let mut in_text_node = false;
    let mut current_node_id: Option<XmlNodeId> = None;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "p") {
                    node_counter = 0; // Reset at paragraph boundary
                    writer
                        .write_event(Event::Start(e.clone()))
                        .map_err(std::io::Error::other)?;
                } else if is_w_element(name_str, "t") {
                    in_text_node = true;
                    current_node_id = Some(node_counter);

                    // Check if this node has a replacement
                    if let Some(replacement) = replacements.get(&node_counter) {
                        // Set xml:space="preserve" if replacement has leading/trailing whitespace
                        let needs_preserve = replacement.starts_with(char::is_whitespace)
                            || replacement.ends_with(char::is_whitespace);

                        let mut elem = e.clone();
                        if needs_preserve {
                            elem.push_attribute(("xml:space", "preserve"));
                        }
                        writer
                            .write_event(Event::Start(elem))
                            .map_err(std::io::Error::other)?;
                    } else {
                        writer
                            .write_event(Event::Start(e.clone()))
                            .map_err(std::io::Error::other)?;
                    }
                } else {
                    writer
                        .write_event(Event::Start(e.clone()))
                        .map_err(std::io::Error::other)?;
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "t") {
                    in_text_node = false;
                    current_node_id = None;
                    node_counter += 1;
                }

                writer
                    .write_event(Event::End(e.clone()))
                    .map_err(std::io::Error::other)?;
            }
            Ok(Event::Text(ref e)) if in_text_node => {
                // If this node has a replacement, emit the replacement instead of original text
                if let Some(node_id) = current_node_id {
                    if let Some(replacement) = replacements.get(&node_id) {
                        let escaped = escape_text(replacement);
                        // BytesText::from_escaped expects already-escaped text
                        let text = BytesText::from_escaped(&escaped);
                        writer
                            .write_event(Event::Text(text))
                            .map_err(std::io::Error::other)?;
                    } else {
                        // No replacement, emit original text
                        writer
                            .write_event(Event::Text(e.clone()))
                            .map_err(std::io::Error::other)?;
                    }
                } else {
                    writer
                        .write_event(Event::Text(e.clone()))
                        .map_err(std::io::Error::other)?;
                }
            }
            Ok(Event::Empty(ref e)) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "p") {
                    node_counter = 0; // Reset at paragraph boundary
                }

                writer
                    .write_event(Event::Empty(e.clone()))
                    .map_err(std::io::Error::other)?;
            }
            Ok(Event::Eof) => {
                // If we hit EOF while inside a text node, the XML is malformed
                if in_text_node {
                    return Err(XmlError::UnexpectedStructure {
                        part: part.to_owned(),
                        message: "Unexpected EOF: unclosed <w:t> element".to_string(),
                    }
                    .into());
                }
                break;
            }
            Ok(other) => {
                writer.write_event(other).map_err(std::io::Error::other)?;
            }
            Err(source) => {
                return Err(XmlError::Malformed {
                    part: part.to_owned(),
                    source,
                }
                .into());
            }
        }
        buf.clear();
    }

    Ok(writer.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Basic replacement ─────────────────────────────────────────────────────

    #[test]
    fn replace_single_text_node() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "new".to_string());

        let output = apply_replacements(xml, &replacements, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("<w:t>new</w:t>"));
        assert!(!output_str.contains("old"));
    }

    #[test]
    fn replace_multiple_nodes() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>first</w:t></w:r>
            <w:r><w:t>second</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "alpha".to_string());
        replacements.insert(1, "beta".to_string());

        let output = apply_replacements(xml, &replacements, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("alpha"));
        assert!(output_str.contains("beta"));
        assert!(!output_str.contains("first"));
        assert!(!output_str.contains("second"));
    }

    #[test]
    fn preserve_unchanged_nodes() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>keep</w:t></w:r>
            <w:r><w:t>replace</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(1, "changed".to_string());

        let output = apply_replacements(xml, &replacements, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("keep"));
        assert!(output_str.contains("changed"));
        assert!(!output_str.contains("replace"));
    }

    // ── Escaping ──────────────────────────────────────────────────────────────

    #[test]
    fn escape_special_characters() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "<script>alert('XSS')</script>".to_string());

        let output = apply_replacements(xml, &replacements, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("&lt;script&gt;"));
        assert!(output_str.contains("&apos;"));
        assert!(!output_str.contains("<script>"));
    }

    #[test]
    fn escape_ampersand() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "Ada & Co".to_string());

        let output = apply_replacements(xml, &replacements, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        eprintln!("output_str = {}", output_str);
        assert!(output_str.contains("Ada &amp; Co"));
    }

    // ── Whitespace preservation ───────────────────────────────────────────────

    #[test]
    fn set_xml_space_for_leading_whitespace() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "  leading".to_string());

        let output = apply_replacements(xml, &replacements, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains(r#"xml:space="preserve""#));
        assert!(output_str.contains("  leading"));
    }

    #[test]
    fn set_xml_space_for_trailing_whitespace() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "trailing  ".to_string());

        let output = apply_replacements(xml, &replacements, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains(r#"xml:space="preserve""#));
        assert!(output_str.contains("trailing  "));
    }

    #[test]
    fn no_xml_space_for_no_whitespace() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "no_whitespace".to_string());

        let output = apply_replacements(xml, &replacements, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(!output_str.contains(r#"xml:space="preserve""#));
    }

    // ── Paragraph boundaries ──────────────────────────────────────────────────

    #[test]
    fn reset_node_counter_per_paragraph() {
        let xml =
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body>
                <w:p><w:r><w:t>p1n0</w:t></w:r></w:p>
                <w:p><w:r><w:t>p2n0</w:t></w:r></w:p>
            </w:body>
        </w:document>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "replaced".to_string());

        let output = apply_replacements(xml, &replacements, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        // Both paragraphs' node 0 should be replaced
        let count = output_str.matches("replaced").count();
        assert_eq!(count, 2);
    }

    // ── Error handling ────────────────────────────────────────────────────────

    #[test]
    fn malformed_xml_returns_error() {
        let xml = b"<w:p><w:t>unclosed";
        let replacements = HashMap::new();

        let result = apply_replacements(xml, &replacements, "test");
        assert!(result.is_err());
    }

    // ── Empty replacements ────────────────────────────────────────────────────

    #[test]
    fn empty_replacements_preserves_xml() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>text</w:t></w:r>
        </w:p>"#;

        let replacements = HashMap::new();
        let output = apply_replacements(xml, &replacements, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("text"));
    }
}
