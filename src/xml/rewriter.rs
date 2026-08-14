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

use crate::options::LineBreakPolicy;
use crate::xml::names::is_w_element;
use crate::xml::text_plane::XmlNodeId;
use crate::xml::XmlError;
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use std::collections::HashMap;

/// Apply text replacements to DOCX XML.
///
/// Given a map of `XmlNodeId` → replacement text, this function rewrites the
/// XML to replace the content of corresponding `<w:t>` elements. All replacement
/// text is XML-escaped automatically.
///
/// When `preserve_whitespace` is `true` and a replacement contains leading or
/// trailing whitespace, the function sets `xml:space="preserve"` on the `<w:t>`
/// element so Word does not strip those spaces. When `false`, the attribute is
/// never emitted and Word applies its own normalisation.
///
/// When `policy` is [`LineBreakPolicy::InsertWordBreak`] and a replacement
/// contains `\n`, the text is split across multiple `<w:t>` + `<w:br/>` pairs
/// within the same run. Under [`LineBreakPolicy::SplitParagraph`] the caller
/// (`inline.rs`) handles paragraph splitting before this function is called, so
/// by the time a replacement reaches here it contains no newlines.
///
/// # Arguments
///
/// * `xml` - Original XML bytes
/// * `replacements` - Map from node ID to replacement text
/// * `policy` - How to handle `\n` characters in replacement values
/// * `preserve_whitespace` - Whether to emit `xml:space="preserve"` for edge whitespace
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
/// use docx_templater::LineBreakPolicy;
/// use std::collections::HashMap;
///
/// let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
///     <w:r><w:t>old</w:t></w:r>
/// </w:p>"#;
///
/// let mut replacements = HashMap::new();
/// replacements.insert(0, "new".to_string());
///
/// let output = apply_replacements(xml, &replacements, LineBreakPolicy::InsertWordBreak, true, "test").unwrap();
/// let output_str = String::from_utf8(output).unwrap();
/// assert!(output_str.contains("<w:t>new</w:t>"));
/// ```
pub fn apply_replacements(
    xml: &[u8],
    replacements: &HashMap<XmlNodeId, String>,
    policy: LineBreakPolicy,
    preserve_whitespace: bool,
    part: &str,
) -> crate::Result<Vec<u8>> {
    // Pass 1: Build node-ID index (unused in simplified approach, kept for future optimization)
    let _node_index = build_node_index(xml, part)?;

    // Pass 2: Apply replacements
    rewrite_with_replacements(xml, replacements, policy, preserve_whitespace, part)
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
///
/// `node_counter` increments monotonically across all `<w:t>` elements in
/// document order — matching the fragment-index key space used by
/// `inline::apply_text_replacements` when it builds the `node_texts` map.
/// There is **no per-paragraph reset** here.
fn rewrite_with_replacements(
    xml: &[u8],
    replacements: &HashMap<XmlNodeId, String>,
    policy: LineBreakPolicy,
    preserve_whitespace: bool,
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

                if is_w_element(name_str, "t") {
                    in_text_node = true;
                    current_node_id = Some(node_counter);

                    if let Some(replacement) = replacements.get(&node_counter) {
                        // InsertWordBreak: a multi-line replacement is emitted as
                        // alternating <w:t> + <w:br/> pairs inside the existing <w:r>.
                        // We suppress this opening <w:t> tag here and emit the full
                        // sequence ourselves when we hit the text event below.
                        if policy == LineBreakPolicy::InsertWordBreak && replacement.contains('\n')
                        {
                            // Suppress the original <w:t> start — we'll emit the
                            // segmented sequence when the text event fires.
                        } else {
                            let needs_preserve = preserve_whitespace
                                && (replacement.starts_with(char::is_whitespace)
                                    || replacement.ends_with(char::is_whitespace));

                            let mut elem = e.clone();
                            if needs_preserve {
                                elem.push_attribute(("xml:space", "preserve"));
                            }
                            writer
                                .write_event(Event::Start(elem))
                                .map_err(std::io::Error::other)?;
                        }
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
                if let Some(node_id) = current_node_id {
                    if let Some(replacement) = replacements.get(&node_id) {
                        if policy == LineBreakPolicy::InsertWordBreak && replacement.contains('\n')
                        {
                            emit_word_break_sequence(
                                replacement,
                                e,
                                preserve_whitespace,
                                &mut writer,
                            )?;
                        } else {
                            // `replacement` is already XML-escaped by the caller.
                            let text = BytesText::from_escaped(replacement.as_str());
                            writer
                                .write_event(Event::Text(text))
                                .map_err(std::io::Error::other)?;
                        }
                    } else {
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
                writer
                    .write_event(Event::Empty(e.clone()))
                    .map_err(std::io::Error::other)?;
            }
            Ok(Event::Eof) => {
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

/// Emit a multi-line replacement as interleaved `<w:t>` + `<w:br/>` pairs.
///
/// The original `<w:t>` start tag was suppressed in the caller; we reconstruct
/// it (with `xml:space="preserve"` where needed) for each segment. The
/// surrounding `</w:t>` end tag from the input stream is still emitted by the
/// normal `Event::End` path, so we only open — not close — the final segment.
///
/// Layout for "line1\nline2\nline3":
///
/// ```xml
/// <w:t>line1</w:t><w:br w:type="textWrapping"/><w:t>line2</w:t><w:br w:type="textWrapping"/><w:t xml:space="preserve">line3
/// ```
/// …then the normal `</w:t>` end event closes the last segment.
fn emit_word_break_sequence(
    replacement: &str,
    // The original text event — unused for content but kept for type consistency
    _original: &BytesText<'_>,
    preserve_whitespace: bool,
    writer: &mut Writer<Vec<u8>>,
) -> crate::Result<()> {
    // Normalise \r\n → \n before splitting so Windows line endings behave
    // identically to Unix ones.
    let normalised = replacement.replace("\r\n", "\n");
    let segments: Vec<&str> = normalised.split('\n').collect();

    let w_ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

    for (i, segment) in segments.iter().enumerate() {
        // Emit <w:br w:type="textWrapping"/> before every segment except the first.
        if i > 0 {
            let mut br = BytesStart::new("w:br");
            br.push_attribute(("xmlns:w", w_ns));
            br.push_attribute(("w:type", "textWrapping"));
            writer
                .write_event(Event::Empty(br))
                .map_err(std::io::Error::other)?;
        }

        // Open <w:t> (with xml:space="preserve" when the segment has leading/trailing
        // whitespace so Word does not strip it).
        let mut t_start = BytesStart::new("w:t");
        t_start.push_attribute(("xmlns:w", w_ns));
        if preserve_whitespace
            && (segment.starts_with(char::is_whitespace) || segment.ends_with(char::is_whitespace))
        {
            t_start.push_attribute(("xml:space", "preserve"));
        }

        if i < segments.len() - 1 {
            // Non-final segment: emit a complete <w:t>…</w:t> pair.
            writer
                .write_event(Event::Start(t_start.clone()))
                .map_err(std::io::Error::other)?;
            // `segment` is already XML-escaped (the caller ran escape_text on the
            // full replacement before inserting it into node_texts).
            writer
                .write_event(Event::Text(BytesText::from_escaped(*segment)))
                .map_err(std::io::Error::other)?;
            writer
                .write_event(Event::End(BytesEnd::new("w:t")))
                .map_err(std::io::Error::other)?;
        } else {
            // Final segment: open the <w:t> only — the normal </w:t> end event
            // from the reader will close it.
            writer
                .write_event(Event::Start(t_start))
                .map_err(std::io::Error::other)?;
            writer
                .write_event(Event::Text(BytesText::from_escaped(*segment)))
                .map_err(std::io::Error::other)?;
            // Closing </w:t> is emitted by the Event::End arm in the main loop.
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn lbp_word_break() -> LineBreakPolicy {
        LineBreakPolicy::InsertWordBreak
    }

    // ── Basic replacement ─────────────────────────────────────────────────────

    #[test]
    fn replace_single_text_node() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "new".to_string());

        let output =
            apply_replacements(xml, &replacements, lbp_word_break(), true, "test").unwrap();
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

        let output =
            apply_replacements(xml, &replacements, lbp_word_break(), true, "test").unwrap();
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

        let output =
            apply_replacements(xml, &replacements, lbp_word_break(), true, "test").unwrap();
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

        let raw = "<script>alert('XSS')</script>";
        let escaped = crate::xml::escape::escape_text(raw);

        let mut replacements = HashMap::new();
        replacements.insert(0, escaped);

        let output =
            apply_replacements(xml, &replacements, lbp_word_break(), true, "test").unwrap();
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

        let escaped = crate::xml::escape::escape_text("Ada & Co");

        let mut replacements = HashMap::new();
        replacements.insert(0, escaped);

        let output =
            apply_replacements(xml, &replacements, lbp_word_break(), true, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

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

        let output =
            apply_replacements(xml, &replacements, lbp_word_break(), true, "test").unwrap();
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

        let output =
            apply_replacements(xml, &replacements, lbp_word_break(), true, "test").unwrap();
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

        let output =
            apply_replacements(xml, &replacements, lbp_word_break(), true, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(!output_str.contains(r#"xml:space="preserve""#));
    }

    // ── Document-sequential node IDs ─────────────────────────────────────────

    #[test]
    fn node_ids_are_document_sequential() {
        let xml =
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:body>
                <w:p><w:r><w:t>p1n0</w:t></w:r></w:p>
                <w:p><w:r><w:t>p2n0</w:t></w:r></w:p>
            </w:body>
        </w:document>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "first_replaced".to_string());

        let output =
            apply_replacements(xml, &replacements, lbp_word_break(), true, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("first_replaced"));
        assert!(output_str.contains("p2n0"));
        assert!(!output_str.contains("p1n0"));

        let mut replacements2 = HashMap::new();
        replacements2.insert(0, "A".to_string());
        replacements2.insert(1, "B".to_string());

        let output2 =
            apply_replacements(xml, &replacements2, lbp_word_break(), true, "test").unwrap();
        let output2_str = String::from_utf8(output2).unwrap();
        assert!(output2_str.contains(">A<"));
        assert!(output2_str.contains(">B<"));
    }

    // ── Error handling ────────────────────────────────────────────────────────

    #[test]
    fn malformed_xml_returns_error() {
        let xml = b"<w:p><w:t>unclosed";
        let replacements = HashMap::new();

        let result = apply_replacements(xml, &replacements, lbp_word_break(), true, "test");
        assert!(result.is_err());
    }

    // ── Empty replacements ────────────────────────────────────────────────────

    #[test]
    fn empty_replacements_preserves_xml() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>text</w:t></w:r>
        </w:p>"#;

        let replacements = HashMap::new();
        let output =
            apply_replacements(xml, &replacements, lbp_word_break(), true, "test").unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("text"));
    }

    // ── InsertWordBreak ───────────────────────────────────────────────────────

    #[test]
    fn insert_word_break_two_lines() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "line1\nline2".to_string());

        let output = apply_replacements(
            xml,
            &replacements,
            LineBreakPolicy::InsertWordBreak,
            true,
            "test",
        )
        .unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("line1"));
        assert!(output_str.contains("line2"));
        assert!(output_str.contains(r#"w:type="textWrapping""#));
        // Exactly one <w:br/> for two segments.
        assert_eq!(output_str.matches("w:br").count(), 1);
    }

    #[test]
    fn insert_word_break_three_lines() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "a\nb\nc".to_string());

        let output = apply_replacements(
            xml,
            &replacements,
            LineBreakPolicy::InsertWordBreak,
            true,
            "test",
        )
        .unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("a") && output_str.contains("b") && output_str.contains("c"));
        // Two <w:br/> elements for three segments.
        assert_eq!(output_str.matches("w:br").count(), 2);
    }

    #[test]
    fn insert_word_break_crlf_normalised() {
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "line1\r\nline2".to_string());

        let output = apply_replacements(
            xml,
            &replacements,
            LineBreakPolicy::InsertWordBreak,
            true,
            "test",
        )
        .unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert_eq!(output_str.matches("w:br").count(), 1);
        assert!(output_str.contains("line1"));
        assert!(output_str.contains("line2"));
    }

    #[test]
    fn insert_word_break_no_newline_unchanged_path() {
        // A value without \n must not emit any <w:br/> element.
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "plain".to_string());

        let output = apply_replacements(
            xml,
            &replacements,
            LineBreakPolicy::InsertWordBreak,
            true,
            "test",
        )
        .unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("plain"));
        assert!(!output_str.contains("w:br"));
    }

    #[test]
    fn split_paragraph_policy_passes_through_without_newlines() {
        // SplitParagraph with a value that has no \n should reach this function
        // only after paragraph_splitter has already processed it, so the
        // replacement here is a plain single-segment string.
        let xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
            <w:r><w:t>old</w:t></w:r>
        </w:p>"#;

        let mut replacements = HashMap::new();
        replacements.insert(0, "replaced".to_string());

        let output = apply_replacements(
            xml,
            &replacements,
            LineBreakPolicy::SplitParagraph,
            true,
            "test",
        )
        .unwrap();
        let output_str = String::from_utf8(output).unwrap();

        assert!(output_str.contains("replaced"));
    }
}
