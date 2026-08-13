//! TextPlane abstraction for DOCX text extraction.
//!
//! Word frequently splits visible text across multiple XML `<w:t>` nodes due to
//! formatting, spellcheck, or editor behavior. For example, `{{user.name}}` may
//! appear as:
//!
//! ```xml
//! <w:r><w:t>{{user.</w:t></w:r>
//! <w:r><w:t>name}}</w:t></w:r>
//! ```
//!
//! The `TextPlane` reconstructs the logical text string and maintains a mapping
//! from character offsets back to the original XML `<w:t>` nodes, enabling
//! precise replacement operations.

use crate::xml::names::is_w_element;
use crate::xml::XmlError;
use quick_xml::events::Event;
use quick_xml::Reader;

/// Index identifying a `<w:t>` element within a paragraph.
///
/// Node IDs are assigned sequentially (0, 1, 2, ...) as `<w:t>` elements are
/// encountered. IDs are **paragraph-scoped** (reset at each `<w:p>` boundary).
pub type XmlNodeId = usize;

/// Logical text extracted from a DOCX container with offset mapping.
///
/// # Example
///
/// ```text
/// XML:  <w:p>
///         <w:r><w:t>{{user.</w:t></w:r>
///         <w:r><w:t>name}}</w:t></w:r>
///       </w:p>
///
/// TextPlane {
///   text: "{{user.name}}",
///   fragments: [
///     TextFragment { start: 0, end: 8, node_id: 0 },   // "{{user."
///     TextFragment { start: 8, end: 14, node_id: 1 },  // "name}}"
///   ]
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextPlane {
    /// Concatenated logical text from all `<w:t>` nodes.
    pub text: String,
    /// Mapping from character ranges to source XML nodes.
    pub fragments: Vec<TextFragment>,
}

/// A contiguous range of text within a `TextPlane` that originated from a single `<w:t>` node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFragment {
    /// Start byte offset in `TextPlane::text` (inclusive).
    pub start: usize,
    /// End byte offset in `TextPlane::text` (exclusive).
    pub end: usize,
    /// ID of the source `<w:t>` element.
    pub node_id: XmlNodeId,
}

impl TextPlane {
    /// Create an empty TextPlane.
    pub fn new() -> Self {
        Self {
            text: String::new(),
            fragments: Vec::new(),
        }
    }

    /// Append text from a `<w:t>` node.
    pub fn append_text(&mut self, text: &str, node_id: XmlNodeId) {
        if text.is_empty() {
            return;
        }

        let start = self.text.len();
        self.text.push_str(text);
        let end = self.text.len();

        self.fragments.push(TextFragment {
            start,
            end,
            node_id,
        });
    }

    /// Return the node IDs that contribute to the character range `[start, end)`.
    ///
    /// Used by the rewriter to determine which `<w:t>` nodes to modify when
    /// replacing a substring.
    pub fn nodes_in_range(&self, start: usize, end: usize) -> Vec<XmlNodeId> {
        self.fragments
            .iter()
            .filter(|frag| frag.start < end && frag.end > start)
            .map(|frag| frag.node_id)
            .collect()
    }
}

impl Default for TextPlane {
    fn default() -> Self {
        Self::new()
    }
}

/// Extract a TextPlane from DOCX XML.
///
/// This function parses the XML, identifies `<w:t>` elements, concatenates their
/// text content, and builds offset mappings. Node IDs are paragraph-scoped
/// (reset at each `<w:p>` boundary).
///
/// # Errors
///
/// Returns [`XmlError::Malformed`] if the XML is invalid.
///
/// # Example
///
/// ```
/// use docx_templater::xml::text_plane::extract_text_plane;
///
/// let xml = br#"
/// <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
///   <w:body>
///     <w:p>
///       <w:r><w:t>Hello </w:t></w:r>
///       <w:r><w:t>World</w:t></w:r>
///     </w:p>
///   </w:body>
/// </w:document>
/// "#;
///
/// let plane = extract_text_plane(xml).unwrap();
/// assert_eq!(plane.text, "Hello World");
/// assert_eq!(plane.fragments.len(), 2);
/// ```
pub fn extract_text_plane(xml: &[u8]) -> crate::Result<TextPlane> {
    extract_text_plane_impl(xml, "unknown")
}

/// Internal implementation with part name for error context.
pub(crate) fn extract_text_plane_impl(xml: &[u8], part: &str) -> crate::Result<TextPlane> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false); // Preserve whitespace
    reader.config_mut().check_end_names = true; // Enforce matching end tags

    let mut plane = TextPlane::new();
    let mut node_counter = 0usize;
    let mut in_text_node = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "p") {
                    // Reset node counter at paragraph boundary
                    node_counter = 0;
                } else if is_w_element(name_str, "t") {
                    in_text_node = true;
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
            Ok(Event::Text(ref e)) if in_text_node => {
                // decode() decodes the text
                let text = e.decode().map_err(|err| XmlError::Malformed {
                    part: part.to_owned(),
                    source: quick_xml::Error::Encoding(err),
                })?;

                plane.append_text(&text, node_counter);
            }
            Ok(Event::GeneralRef(ref e)) if in_text_node => {
                // Handle entity references like &amp;, &lt;, &gt;, etc.
                let entity_name = e.decode().map_err(|err| XmlError::Malformed {
                    part: part.to_owned(),
                    source: quick_xml::Error::Encoding(err),
                })?;

                let entity_char = match entity_name.as_ref() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    _ => {
                        // Unknown entity reference - return error
                        return Err(XmlError::UnexpectedStructure {
                            part: part.to_owned(),
                            message: format!("Unknown entity reference: &{};", entity_name),
                        }
                        .into());
                    }
                };

                plane.append_text(entity_char, node_counter);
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
        buf.clear();
    }

    Ok(plane)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── TextPlane construction ────────────────────────────────────────────────

    #[test]
    fn new_creates_empty_plane() {
        let plane = TextPlane::new();
        assert_eq!(plane.text, "");
        assert_eq!(plane.fragments.len(), 0);
    }

    #[test]
    fn append_text_adds_fragment() {
        let mut plane = TextPlane::new();
        plane.append_text("hello", 0);
        assert_eq!(plane.text, "hello");
        assert_eq!(plane.fragments.len(), 1);
        assert_eq!(plane.fragments[0].start, 0);
        assert_eq!(plane.fragments[0].end, 5);
        assert_eq!(plane.fragments[0].node_id, 0);
    }

    #[test]
    fn append_text_concatenates() {
        let mut plane = TextPlane::new();
        plane.append_text("hello", 0);
        plane.append_text(" world", 1);
        assert_eq!(plane.text, "hello world");
        assert_eq!(plane.fragments.len(), 2);
        assert_eq!(plane.fragments[1].start, 5);
        assert_eq!(plane.fragments[1].end, 11);
    }

    #[test]
    fn append_empty_text_is_ignored() {
        let mut plane = TextPlane::new();
        plane.append_text("hello", 0);
        plane.append_text("", 1);
        assert_eq!(plane.text, "hello");
        assert_eq!(plane.fragments.len(), 1);
    }

    #[test]
    fn nodes_in_range_finds_overlapping_nodes() {
        let mut plane = TextPlane::new();
        plane.append_text("hello", 0); // 0..5
        plane.append_text(" ", 1); // 5..6
        plane.append_text("world", 2); // 6..11

        // Range covers nodes 0 and 1
        let nodes = plane.nodes_in_range(0, 6);
        assert_eq!(nodes, vec![0, 1]);

        // Range covers only node 2
        let nodes = plane.nodes_in_range(6, 11);
        assert_eq!(nodes, vec![2]);

        // Range covers all nodes
        let nodes = plane.nodes_in_range(0, 11);
        assert_eq!(nodes, vec![0, 1, 2]);
    }

    // ── extract_text_plane ────────────────────────────────────────────────────

    #[test]
    fn extract_single_text_node() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>Hello</w:t></w:r>
        </w:p>"#;

        let plane = extract_text_plane(xml).unwrap();
        assert_eq!(plane.text, "Hello");
        assert_eq!(plane.fragments.len(), 1);
    }

    #[test]
    fn extract_multiple_text_nodes() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>Hello </w:t></w:r>
            <w:r><w:t>World</w:t></w:r>
        </w:p>"#;

        let plane = extract_text_plane(xml).unwrap();
        assert_eq!(plane.text, "Hello World");
        assert_eq!(plane.fragments.len(), 2);
        assert_eq!(plane.fragments[0].node_id, 0);
        assert_eq!(plane.fragments[1].node_id, 1);
    }

    #[test]
    fn extract_split_placeholder() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>{{user.</w:t></w:r>
            <w:r><w:t>name}}</w:t></w:r>
        </w:p>"#;

        let plane = extract_text_plane(xml).unwrap();
        assert_eq!(plane.text, "{{user.name}}");
        assert_eq!(plane.fragments.len(), 2);

        // First fragment: "{{user."
        assert_eq!(plane.fragments[0].start, 0);
        assert_eq!(plane.fragments[0].end, 7); // "{{user." is 7 chars
        assert_eq!(plane.fragments[0].node_id, 0);

        // Second fragment: "name}}"
        assert_eq!(plane.fragments[1].start, 7);
        assert_eq!(plane.fragments[1].end, 13);
        assert_eq!(plane.fragments[1].node_id, 1);
    }

    #[test]
    fn extract_resets_node_counter_per_paragraph() {
        let xml =
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body>
                <w:p>
                    <w:r><w:t>First</w:t></w:r>
                    <w:r><w:t>Paragraph</w:t></w:r>
                </w:p>
                <w:p>
                    <w:r><w:t>Second</w:t></w:r>
                    <w:r><w:t>Paragraph</w:t></w:r>
                </w:p>
            </w:body>
        </w:document>"#;

        let plane = extract_text_plane(xml).unwrap();
        // Text from both paragraphs concatenated
        assert_eq!(plane.text, "FirstParagraphSecondParagraph");
        // Node IDs restart at each <w:p>
        assert_eq!(plane.fragments[0].node_id, 0); // First in para 1
        assert_eq!(plane.fragments[1].node_id, 1); // Second in para 1
        assert_eq!(plane.fragments[2].node_id, 0); // First in para 2 (reset!)
        assert_eq!(plane.fragments[3].node_id, 1); // Second in para 2
    }

    #[test]
    fn extract_preserves_whitespace() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t xml:space="preserve">  leading</w:t></w:r>
            <w:r><w:t xml:space="preserve">trailing  </w:t></w:r>
        </w:p>"#;

        let plane = extract_text_plane(xml).unwrap();
        assert_eq!(plane.text, "  leadingtrailing  ");
    }

    #[test]
    fn extract_empty_xml_returns_empty_plane() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"></w:document>"#;
        let plane = extract_text_plane(xml).unwrap();
        assert_eq!(plane.text, "");
        assert_eq!(plane.fragments.len(), 0);
    }

    #[test]
    fn extract_malformed_xml_returns_error() {
        let xml = b"<w:p><w:t>unclosed";
        let result = extract_text_plane(xml);
        assert!(result.is_err());
    }

    #[test]
    fn extract_handles_escaped_entities() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>Ada &amp; Co</w:t></w:r>
        </w:p>"#;

        let plane = extract_text_plane(xml).unwrap();
        assert_eq!(plane.text, "Ada & Co");
    }
}
