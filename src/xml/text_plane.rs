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

use crate::xml::XmlError;
use crate::xml::names::is_w_element;
use quick_xml::Reader;
use quick_xml::events::Event;

/// Index identifying a `<w:t>` element within a paragraph.
///
/// Node IDs are assigned sequentially (0, 1, 2, ...) as `<w:t>` elements are
/// encountered. IDs are **paragraph-scoped** (reset at each `<w:p>` boundary).
pub type XmlNodeId = usize;

/// The text-offset extent of a single `<w:p>` element within a `TextPlane`.
///
/// `text_start` and `text_end` are byte offsets into `TextPlane::text` — the
/// half-open range `[text_start, text_end)` covers all text that originated
/// from `<w:t>` nodes inside this paragraph.  When a paragraph has no `<w:t>`
/// children both values equal the cursor position at the time the `<w:p>` was
/// entered, so `text_start == text_end`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParagraphBoundary {
    /// Sequential paragraph index (0-based, document order).
    pub index: usize,
    /// Offset of the first character belonging to this paragraph (inclusive).
    pub text_start: usize,
    /// Offset one past the last character belonging to this paragraph (exclusive).
    pub text_end: usize,
}

/// The text-offset extent of a single `<w:tr>` (table row) element within a `TextPlane`.
///
/// Mirrors `ParagraphBoundary` at the row level.  `text_start` and `text_end`
/// are the union of all `<w:t>` text that originated from `<w:p>` nodes inside
/// this row.  A row with no text content has `text_start == text_end`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowBoundary {
    /// Sequential row index (0-based, document order across the entire part).
    pub index: usize,
    /// Offset of the first character belonging to this row (inclusive).
    pub text_start: usize,
    /// Offset one past the last character belonging to this row (exclusive).
    pub text_end: usize,
}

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
    /// One entry per `<w:p>` element, in document order.
    pub boundaries: Vec<ParagraphBoundary>,
    /// One entry per `<w:tr>` element, in document order.
    pub boundaries_row: Vec<RowBoundary>,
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
            boundaries: Vec::new(),
            boundaries_row: Vec::new(),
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

    /// Return the fragment indices (positions in `self.fragments`) that
    /// contribute to the character range `[start, end)`.
    ///
    /// Fragment indices are sequential across the entire document — they are
    /// **not** paragraph-scoped.  The returned values are used as keys into
    /// `apply_text_replacements`'s `node_texts` map and as node IDs by the
    /// XML rewriter, both of which use the same document-sequential scheme.
    ///
    /// Used by the rewriter to determine which `<w:t>` nodes to modify when
    /// replacing a substring.
    pub fn nodes_in_range(&self, start: usize, end: usize) -> Vec<XmlNodeId> {
        self.fragments
            .iter()
            .enumerate()
            .filter(|(_, frag)| frag.start < end && frag.end > start)
            .map(|(idx, _)| idx)
            .collect()
    }

    /// Return the indices of paragraphs whose entire text content is covered
    /// by the half-open range `[start, end)`.
    ///
    /// A paragraph is "covered" when `start <= para.text_start` and
    /// `para.text_end <= end`. Tag-only paragraphs (where `text_start ==
    /// text_end`) are included when `start <= text_start && text_start <= end`
    /// — i.e. the empty range falls inside the removal region.
    ///
    /// Used by the evaluator to decide whether a block removal should become
    /// a `ParagraphRemoval` (whole-element delete) rather than a `BlockRemoval`
    /// (text-content erase).
    pub fn paragraphs_in_range(&self, start: usize, end: usize) -> Vec<usize> {
        self.boundaries
            .iter()
            .filter(|b| {
                if b.text_start == b.text_end {
                    // Empty paragraph: include it when its position falls inside [start, end)
                    start <= b.text_start && b.text_start < end
                } else {
                    start <= b.text_start && b.text_end <= end
                }
            })
            .map(|b| b.index)
            .collect()
    }

    /// Return the indices of table rows whose entire text content is covered
    /// by the half-open range `[start, end)`.
    ///
    /// Mirrors `paragraphs_in_range` at the `<w:tr>` level.  A row is
    /// "covered" when all of its text (the union of text from its `<w:p>`
    /// children) falls inside the range.  Rows with no text content
    /// (`text_start == text_end`) are included when their position falls
    /// inside `[start, end)`.
    ///
    /// Used by the evaluator to decide whether a block should become a
    /// `RowRemoval` (whole-row delete) or fall through to paragraph-level
    /// handling.
    pub fn rows_in_range(&self, start: usize, end: usize) -> Vec<usize> {
        self.boundaries_row
            .iter()
            .filter(|r| {
                if r.text_start == r.text_end {
                    start <= r.text_start && r.text_start < end
                } else {
                    start <= r.text_start && r.text_end <= end
                }
            })
            .map(|r| r.index)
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
    let mut para_counter = 0usize;
    let mut row_counter = 0usize;
    let mut in_text_node = false;
    // Track the text cursor at the moment we entered the current <w:p>.
    let mut current_para_text_start: Option<usize> = None;
    // Track the text cursor at the moment we entered the current <w:tr>.
    let mut current_row_text_start: Option<usize> = None;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let name = e.name();
                let name_str = name.as_ref();

                if is_w_element(name_str, "tr") {
                    current_row_text_start = Some(plane.text.len());
                } else if is_w_element(name_str, "p") {
                    // Reset node counter and record the text cursor at paragraph entry.
                    node_counter = 0;
                    current_para_text_start = Some(plane.text.len());
                } else if is_w_element(name_str, "t") {
                    in_text_node = true;
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.name();
                let name_str = name.as_ref();

                if is_w_element(name_str, "t") {
                    in_text_node = false;
                    node_counter += 1;
                } else if is_w_element(name_str, "p") {
                    // Close the current paragraph boundary.
                    if let Some(text_start) = current_para_text_start.take() {
                        plane.boundaries.push(ParagraphBoundary {
                            index: para_counter,
                            text_start,
                            text_end: plane.text.len(),
                        });
                        para_counter += 1;
                    }
                } else if is_w_element(name_str, "tr") {
                    // Close the current row boundary.
                    if let Some(text_start) = current_row_text_start.take() {
                        plane.boundaries_row.push(RowBoundary {
                            index: row_counter,
                            text_start,
                            text_end: plane.text.len(),
                        });
                        row_counter += 1;
                    }
                }
            }
            Ok(Event::Text(ref e)) if in_text_node => {
                // In quick-xml 0.42, BytesText derefs to &str directly.
                // Reader-produced Text events never contain raw `&` or `<`;
                // entity references arrive as separate GeneralRef events.
                plane.append_text(e.as_ref(), node_counter);
            }
            Ok(Event::GeneralRef(ref e)) if in_text_node => {
                // Handle entity references like &amp;, &lt;, &gt;, etc.
                // In quick-xml 0.42, BytesRef derefs to &str (the reference name).
                // Character references (&#num; / &#xhex;) are resolved via resolve_char_ref().
                let entity_text: std::borrow::Cow<str> = if e.is_char_ref() {
                    let ch = e
                        .resolve_char_ref()
                        .map_err(|source| XmlError::Malformed {
                            part: part.to_owned(),
                            source,
                        })?
                        .ok_or_else(|| XmlError::UnexpectedStructure {
                            part: part.to_owned(),
                            message: format!("Unresolvable character reference: &{};", e.as_ref()),
                        })?;
                    let mut buf = [0u8; 4];
                    std::borrow::Cow::Owned(ch.encode_utf8(&mut buf).to_owned())
                } else {
                    let resolved = match e.as_ref() {
                        "amp" => "&",
                        "lt" => "<",
                        "gt" => ">",
                        "quot" => "\"",
                        "apos" => "'",
                        other => {
                            return Err(XmlError::UnexpectedStructure {
                                part: part.to_owned(),
                                message: format!("Unknown entity reference: &{};", other),
                            }
                            .into());
                        }
                    };
                    std::borrow::Cow::Borrowed(resolved)
                };

                plane.append_text(&entity_text, node_counter);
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
    #![allow(clippy::unwrap_used, clippy::expect_used)]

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
        plane.append_text("hello", 0); // fragment 0, node_id 0, text 0..5
        plane.append_text(" ", 1); // fragment 1, node_id 1, text 5..6
        plane.append_text("world", 2); // fragment 2, node_id 2, text 6..11

        // Range covers fragments 0 and 1
        let nodes = plane.nodes_in_range(0, 6);
        assert_eq!(nodes, vec![0, 1]);

        // Range covers only fragment 2
        let nodes = plane.nodes_in_range(6, 11);
        assert_eq!(nodes, vec![2]);

        // Range covers all fragments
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

    // ── ParagraphBoundary tracking ────────────────────────────────────────────

    #[test]
    fn boundaries_recorded_for_each_paragraph() {
        let xml =
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body>
                <w:p><w:r><w:t>Hello</w:t></w:r></w:p>
                <w:p><w:r><w:t>World</w:t></w:r></w:p>
            </w:body>
        </w:document>"#;

        let plane = extract_text_plane(xml).unwrap();
        assert_eq!(plane.boundaries.len(), 2);
        assert_eq!(plane.boundaries[0].index, 0);
        assert_eq!(plane.boundaries[0].text_start, 0);
        assert_eq!(plane.boundaries[0].text_end, 5); // "Hello"
        assert_eq!(plane.boundaries[1].index, 1);
        assert_eq!(plane.boundaries[1].text_start, 5);
        assert_eq!(plane.boundaries[1].text_end, 10); // "World"
    }

    #[test]
    fn empty_paragraph_has_equal_start_and_end() {
        let xml =
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body>
                <w:p><w:r><w:t>Before</w:t></w:r></w:p>
                <w:p></w:p>
                <w:p><w:r><w:t>After</w:t></w:r></w:p>
            </w:body>
        </w:document>"#;

        let plane = extract_text_plane(xml).unwrap();
        assert_eq!(plane.boundaries.len(), 3);
        let empty = &plane.boundaries[1];
        assert_eq!(empty.text_start, empty.text_end); // empty paragraph
    }

    // ── paragraphs_in_range ───────────────────────────────────────────────────

    #[test]
    fn paragraphs_in_range_returns_fully_covered() {
        let xml =
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body>
                <w:p><w:r><w:t>{% if x %}</w:t></w:r></w:p>
                <w:p><w:r><w:t>Body text</w:t></w:r></w:p>
                <w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p>
            </w:body>
        </w:document>"#;

        // text: "{% if x %}Body text{% endif %}"
        //        0         10        19         30
        let plane = extract_text_plane(xml).unwrap();
        let text = &plane.text;
        assert_eq!(text, "{% if x %}Body text{% endif %}");

        // All three paragraphs should be returned when the whole range is covered.
        let indices = plane.paragraphs_in_range(0, text.len());
        assert_eq!(indices, vec![0, 1, 2]);
    }

    #[test]
    fn paragraphs_in_range_excludes_partially_covered() {
        // Para 0: "Hello " (0..6), Para 1: "World" (6..11)
        let xml =
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body>
                <w:p><w:r><w:t>Hello </w:t></w:r></w:p>
                <w:p><w:r><w:t>World</w:t></w:r></w:p>
            </w:body>
        </w:document>"#;

        let plane = extract_text_plane(xml).unwrap();

        // Range covers only the first paragraph fully.
        let indices = plane.paragraphs_in_range(0, 6);
        assert_eq!(indices, vec![0]);

        // Range that only partially overlaps para 1 should NOT include it.
        let indices = plane.paragraphs_in_range(0, 8); // cuts into "World"
        assert_eq!(indices, vec![0]); // para 1 not fully covered
    }

    #[test]
    fn empty_paragraph_included_when_position_in_range() {
        // Para 0: "A" (0..1), Para 1: empty (1..1), Para 2: "B" (1..2)
        let xml =
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body>
                <w:p><w:r><w:t>A</w:t></w:r></w:p>
                <w:p></w:p>
                <w:p><w:r><w:t>B</w:t></w:r></w:p>
            </w:body>
        </w:document>"#;

        let plane = extract_text_plane(xml).unwrap();
        assert_eq!(plane.text, "AB");

        // Range covers all three paragraphs.
        let indices = plane.paragraphs_in_range(0, 2);
        assert_eq!(indices, vec![0, 1, 2]);

        // Range starting at 1 should include the empty paragraph (position 1 is inside [1, 2)).
        let indices = plane.paragraphs_in_range(1, 2);
        assert_eq!(indices, vec![1, 2]);
    }
}
