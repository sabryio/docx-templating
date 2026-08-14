//! Block-level rendering (block removal for conditionals, paragraph extraction
//! and insertion for loop expansion).
//!
//! Handles removing inline text ranges when conditional blocks evaluate to false,
//! removing entire `<w:p>` elements when a conditional spans paragraph boundaries,
//! extracting body paragraphs as a reusable XML fragment for loop cloning, and
//! splicing expanded paragraphs back into the document.

use crate::engine::TextReplacement;
use crate::options::LineBreakPolicy;
use crate::xml::names::is_w_element;
use crate::xml::text_plane::TextPlane;
use crate::xml::XmlError;
use crate::Result;
use quick_xml::events::Event;
use quick_xml::Reader;
use quick_xml::Writer;
use std::io::Cursor;

use super::inline::apply_text_replacements;

/// Remove entire `<w:p>` elements from XML by paragraph index.
///
/// Streams the XML event-by-event, suppressing all events that belong to
/// paragraphs whose 0-based document-order index is listed in `indices`.
/// All other events are forwarded unchanged, so the output is valid XML.
///
/// Paragraph nesting depth is tracked so that nested `<w:p>` elements (which
/// are legal inside table cells) do not cause the outer suppression counter to
/// lose its place.
///
/// # Parameters
///
/// - `xml`     — Raw XML bytes of the document part.
/// - `indices` — **Sorted, deduplicated** list of paragraph indices to delete.
///   (Use `RenderPlan::paragraph_removals()` which guarantees this.)
///
/// # Errors
///
/// Returns `XmlError::Malformed` if the XML is not well-formed.
pub(crate) fn remove_paragraphs(xml: &[u8], indices: &[usize]) -> Result<Vec<u8>> {
    if indices.is_empty() {
        return Ok(xml.to_vec());
    }

    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;

    let mut writer = Writer::new(Cursor::new(Vec::new()));

    // Index of the next `<w:p>` we will encounter (document order, 0-based).
    let mut para_counter: usize = 0;
    // When Some(depth), we are suppressing events inside a paragraph that must
    // be removed. `depth` tracks nested `<w:p>` elements so we correctly find
    // the matching `</w:p>` close, not an inner one.
    let mut suppressing: Option<usize> = None;
    let mut buf = Vec::new();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|source| XmlError::Malformed {
                part: "paragraph removal".to_string(),
                source,
            })?;

        match &event {
            Event::Start(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "p") {
                    if let Some(depth) = suppressing.as_mut() {
                        // Nested <w:p> inside a suppressed paragraph — track depth.
                        *depth += 1;
                    } else if indices.contains(&para_counter) {
                        // Start suppressing this paragraph.
                        suppressing = Some(0);
                        para_counter += 1;
                        buf.clear();
                        continue;
                    } else {
                        para_counter += 1;
                    }
                }

                if suppressing.is_none() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "paragraph removal".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::Empty(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                // A self-closing <w:p/> counts as a complete paragraph.
                if is_w_element(name_str, "p") && suppressing.is_none() {
                    // Not currently suppressing — check if this one should be removed.
                    if indices.contains(&para_counter) {
                        para_counter += 1;
                        buf.clear();
                        continue; // drop this event
                    }
                    para_counter += 1;
                }
                // If suppressing, a nested self-closing <w:p/> doesn't change depth.

                if suppressing.is_none() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "paragraph removal".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::End(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "p") {
                    match suppressing.as_mut() {
                        Some(depth) if *depth > 0 => {
                            // Close of a nested <w:p> — decrease depth, still suppressing.
                            *depth -= 1;
                        }
                        Some(_) => {
                            // Close of the outermost suppressed <w:p> — stop suppressing.
                            suppressing = None;
                            buf.clear();
                            continue; // drop the closing tag too
                        }
                        None => {} // normal close — falls through to write below
                    }
                }

                if suppressing.is_none() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "paragraph removal".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::Eof => break,
            other => {
                if suppressing.is_none() {
                    writer
                        .write_event(other.clone())
                        .map_err(|e| XmlError::Malformed {
                            part: "paragraph removal".to_string(),
                            source: e.into(),
                        })?;
                }
            }
        }

        buf.clear();
    }

    Ok(writer.into_inner().into_inner())
}

/// Extract the raw XML bytes of specific `<w:p>` elements by index.
///
/// Streams the document XML and collects only the `<w:p>` elements whose
/// 0-based document-order index is listed in `indices`.  The returned bytes
/// are a sequence of well-formed `<w:p>...</w:p>` fragments — not a complete
/// XML document — suitable for cloning inside a loop expansion.
///
/// The same nested-`<w:p>` depth tracking as `remove_paragraphs` is used so
/// that table-cell inner paragraphs are not miscounted.
///
/// # Errors
///
/// Returns `XmlError::Malformed` if the XML is not well-formed.
pub(crate) fn extract_paragraphs_xml(xml: &[u8], indices: &[usize]) -> Result<Vec<u8>> {
    if indices.is_empty() {
        return Ok(Vec::new());
    }

    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;

    let mut out = Vec::new();
    let mut writer = Writer::new(Cursor::new(&mut out));

    let mut para_counter: usize = 0;
    // When Some(depth), we are capturing events for a target paragraph.
    let mut capturing: Option<usize> = None;
    let mut buf = Vec::new();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|source| XmlError::Malformed {
                part: "paragraph extraction".to_string(),
                source,
            })?;

        match &event {
            Event::Start(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "p") {
                    if let Some(depth) = capturing.as_mut() {
                        // Nested <w:p> inside a captured paragraph — track depth.
                        *depth += 1;
                    } else if indices.contains(&para_counter) {
                        capturing = Some(0);
                        para_counter += 1;
                    } else {
                        para_counter += 1;
                    }
                }
                if capturing.is_some() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "paragraph extraction".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::Empty(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");
                if is_w_element(name_str, "p") && capturing.is_none() {
                    if indices.contains(&para_counter) {
                        // Self-closing <w:p/> — capture the single event.
                        writer.write_event(event).map_err(|e| XmlError::Malformed {
                            part: "paragraph extraction".to_string(),
                            source: e.into(),
                        })?;
                    }
                    para_counter += 1;
                    buf.clear();
                    continue;
                }
                if capturing.is_some() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "paragraph extraction".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::End(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");
                if is_w_element(name_str, "p") {
                    match capturing.as_mut() {
                        Some(depth) if *depth > 0 => {
                            *depth -= 1;
                            // Still inside a captured paragraph — write the end tag.
                            writer.write_event(event).map_err(|e| XmlError::Malformed {
                                part: "paragraph extraction".to_string(),
                                source: e.into(),
                            })?;
                        }
                        Some(_) => {
                            // Closing tag of the outermost captured paragraph — write it
                            // then stop capturing.
                            writer.write_event(event).map_err(|e| XmlError::Malformed {
                                part: "paragraph extraction".to_string(),
                                source: e.into(),
                            })?;
                            capturing = None;
                        }
                        None => {} // not capturing — skip
                    }
                } else if capturing.is_some() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "paragraph extraction".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::Eof => break,
            other => {
                if capturing.is_some() {
                    writer
                        .write_event(other.clone())
                        .map_err(|e| XmlError::Malformed {
                            part: "paragraph extraction".to_string(),
                            source: e.into(),
                        })?;
                }
            }
        }

        buf.clear();
    }

    drop(writer);
    Ok(out)
}

/// Insert raw XML bytes immediately before the `<w:p>` at `before_index`.
///
/// Streams the document XML and splices `new_xml` (a sequence of `<w:p>`
/// fragments) in front of the paragraph at the given 0-based index. All
/// other events are forwarded unchanged.
///
/// Used by the loop renderer to place expanded body copies before the
/// original template paragraphs, which are then removed by `remove_paragraphs`.
///
/// # Errors
///
/// Returns `XmlError::Malformed` if either the document XML or `new_xml` is
/// not well-formed XML.
pub(crate) fn insert_paragraphs(
    xml: &[u8],
    before_index: usize,
    new_xml: &[u8],
) -> Result<Vec<u8>> {
    if new_xml.is_empty() {
        return Ok(xml.to_vec());
    }

    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;

    let mut writer = Writer::new(Vec::<u8>::new());

    let mut para_counter: usize = 0;
    // Track whether we are inside a nested <w:p> so we count only top-level ones.
    let mut nesting: usize = 0;
    let mut inserted = false;
    let mut buf = Vec::new();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|source| XmlError::Malformed {
                part: "paragraph insertion".to_string(),
                source,
            })?;

        match &event {
            Event::Start(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "p") {
                    if nesting == 0 && para_counter == before_index && !inserted {
                        // Splice the new paragraphs before this one.
                        writer.get_mut().extend_from_slice(new_xml);
                        inserted = true;
                    }
                    if nesting == 0 {
                        para_counter += 1;
                    }
                    nesting += 1;
                }
                writer.write_event(event).map_err(|e| XmlError::Malformed {
                    part: "paragraph insertion".to_string(),
                    source: e.into(),
                })?;
            }
            Event::Empty(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");
                if is_w_element(name_str, "p") && nesting == 0 {
                    if para_counter == before_index && !inserted {
                        writer.get_mut().extend_from_slice(new_xml);
                        inserted = true;
                    }
                    para_counter += 1;
                }
                writer.write_event(event).map_err(|e| XmlError::Malformed {
                    part: "paragraph insertion".to_string(),
                    source: e.into(),
                })?;
            }
            Event::End(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");
                if is_w_element(name_str, "p") && nesting > 0 {
                    nesting -= 1;
                }
                writer.write_event(event).map_err(|e| XmlError::Malformed {
                    part: "paragraph insertion".to_string(),
                    source: e.into(),
                })?;
            }
            Event::Eof => break,
            other => {
                writer
                    .write_event(other.clone())
                    .map_err(|e| XmlError::Malformed {
                        part: "paragraph insertion".to_string(),
                        source: e.into(),
                    })?;
            }
        }

        buf.clear();
    }

    Ok(writer.into_inner())
}
///
/// Converts removal ranges (character offsets) into text replacements with empty
/// strings, then delegates to the inline text replacement infrastructure.
///
/// Adjacent or overlapping removals are merged before conversion to avoid
/// applying multiple modifications to the same text region.
///
/// # Example
///
/// Given text: `"Keep {% if premium %}Premium content{% endif %} this"`
/// And removal: `(5, 47)` (the entire if block)
/// Result: `"Keep  this"`
pub(crate) fn remove_paragraph_blocks(
    xml: &[u8],
    removals: &[(usize, usize)],
    text_plane: &TextPlane,
) -> Result<Vec<u8>> {
    if removals.is_empty() {
        return Ok(xml.to_vec());
    }

    // Sort removals by start position (descending) so we apply them from end to start
    // This prevents offset shifts from affecting later removals
    let mut sorted_removals: Vec<(usize, usize)> = removals.to_vec();
    sorted_removals.sort_by_key(|b| std::cmp::Reverse(b.0)); // Sort descending by start

    // Apply removals to the text plane content from end to start
    let mut result_text = text_plane.text.clone();

    for (start, end) in sorted_removals {
        // Guard against out-of-bounds offsets.  This can happen when block-removal
        // spans are computed against the full document text plane but applied to a
        // shorter extracted row-fragment text plane (e.g. a for-block that straddles
        // a table boundary).  Rather than panicking, return an error so callers can
        // propagate a clean failure.
        if end > result_text.len() || start > end {
            return Err(crate::error::Error::Render(
                crate::engine::RenderError::UnsupportedBlockPlacement {
                    message: format!(
                        "block removal range {}..{} is out of bounds for text of length {} \
                         (for-block may cross a table boundary)",
                        start,
                        end,
                        result_text.len()
                    ),
                    part: None,
                },
            ));
        }
        result_text.replace_range(start..end, "");
    }

    // Create a single text replacement that replaces the entire text plane with the modified text
    // Note: This is a simplification that works correctly but has technical debt:
    // - Replaces entire text even if only parts changed
    // - Requires double text-plane extraction in part_renderer.rs
    // TODO (Phase 7+): Optimize to single-pass rendering with offset tracking
    let replacement = TextReplacement::new(0, text_plane.text.len(), result_text);
    let replacement_refs = vec![&replacement];

    // Delegate to inline text replacement infrastructure
    apply_text_replacements(
        xml,
        &replacement_refs,
        text_plane,
        LineBreakPolicy::InsertWordBreak,
        true,
        "block removal",
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn remove_single_block() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Keep {% if premium %}Premium content{% endif %} this</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        // Remove the entire if block: "{% if premium %}Premium content{% endif %}"
        let removals = vec![(5, 47)];
        let result = remove_paragraph_blocks(xml, &removals, &text_plane).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        // Should keep "Keep " and " this", removing the block
        assert!(result_str.contains("Keep"));
        assert!(result_str.contains("this"));
        assert!(!result_str.contains("Premium content"));
        assert!(!result_str.contains("{% if"));
    }

    #[test]
    fn remove_multiple_blocks_separate() {
        // Test with truly separate (non-adjacent) removals
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Keep {% if a %}A{% endif %} middle {% if b %}B{% endif %} end</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let text = &text_plane.text;

        // Manually find the complete block positions (including closing %}})
        let first_if_start = text.find("{% if a %}").unwrap();
        let first_endif_marker = text.find("{% endif %}").unwrap();
        let first_endif_end = first_endif_marker + "{% endif %}".len();

        let second_if_start = text[first_endif_end..].find("{% if b %}").unwrap() + first_endif_end;
        let second_endif_marker =
            text[second_if_start..].find("{% endif %}").unwrap() + second_if_start;
        let second_endif_end = second_endif_marker + "{% endif %}".len();

        let removals = vec![
            (first_if_start, first_endif_end),
            (second_if_start, second_endif_end),
        ];
        let result = remove_paragraph_blocks(xml, &removals, &text_plane).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("Keep"), "Should contain 'Keep'");
        assert!(result_str.contains("middle"), "Should contain 'middle'");
        assert!(result_str.contains("end"), "Should contain 'end'");
        assert!(
            !result_str.contains("{%"),
            "Should NOT contain any template tags"
        );
        assert!(
            !result_str.contains("%}"),
            "Should NOT contain any template tag endings"
        );
        assert!(!result_str.contains("A"), "Should NOT contain 'A'");
        assert!(!result_str.contains("B"), "Should NOT contain 'B'");
    }

    #[test]
    fn empty_removals_returns_unchanged() {
        let xml =
            b"<w:document><w:body><w:p><w:r><w:t>Text</w:t></w:r></w:p></w:body></w:document>";
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let result = remove_paragraph_blocks(xml, &[], &text_plane).unwrap();
        assert_eq!(result, xml);
    }

    // ── remove_paragraphs ─────────────────────────────────────────────────────

    #[test]
    fn remove_first_paragraph() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Tag paragraph</w:t></w:r></w:p><w:p><w:r><w:t>Body text</w:t></w:r></w:p></w:body></w:document>"#;

        let result = remove_paragraphs(xml, &[0]).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(
            result_str.contains("Body text"),
            "Should keep second paragraph"
        );
        assert!(
            !result_str.contains("Tag paragraph"),
            "Should remove first paragraph"
        );
    }

    #[test]
    fn remove_middle_paragraph() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Before</w:t></w:r></w:p><w:p><w:r><w:t>Remove me</w:t></w:r></w:p><w:p><w:r><w:t>After</w:t></w:r></w:p></w:body></w:document>"#;

        let result = remove_paragraphs(xml, &[1]).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("Before"));
        assert!(result_str.contains("After"));
        assert!(!result_str.contains("Remove me"));
    }

    #[test]
    fn remove_multiple_paragraphs() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if x %}</w:t></w:r></w:p><w:p><w:r><w:t>Body</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;

        // When condition is false, remove all three paragraphs.
        let result = remove_paragraphs(xml, &[0, 1, 2]).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(
            !result_str.contains("{% if"),
            "Tag paragraph should be removed"
        );
        assert!(
            !result_str.contains("Body"),
            "Body paragraph should be removed"
        );
        assert!(
            !result_str.contains("{% endif"),
            "Endif paragraph should be removed"
        );
        // The <w:body> and document wrapper should still be present.
        assert!(result_str.contains("<w:body>"));
    }

    #[test]
    fn remove_paragraphs_empty_indices_returns_unchanged() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>"#;
        let result = remove_paragraphs(xml, &[]).unwrap();
        assert_eq!(result, xml.to_vec());
    }

    // ── extract_paragraphs_xml ────────────────────────────────────────────────

    #[test]
    fn extract_single_paragraph() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Para0</w:t></w:r></w:p><w:p><w:r><w:t>Para1</w:t></w:r></w:p></w:body></w:document>"#;
        let result = extract_paragraphs_xml(xml, &[1]).unwrap();
        let result_str = String::from_utf8_lossy(&result);
        assert!(
            result_str.contains("Para1"),
            "Should extract second paragraph"
        );
        assert!(
            !result_str.contains("Para0"),
            "Should not include first paragraph"
        );
    }

    #[test]
    fn extract_multiple_paragraphs_preserves_order() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>A</w:t></w:r></w:p><w:p><w:r><w:t>B</w:t></w:r></w:p><w:p><w:r><w:t>C</w:t></w:r></w:p></w:body></w:document>"#;
        let result = extract_paragraphs_xml(xml, &[0, 2]).unwrap();
        let result_str = String::from_utf8_lossy(&result);
        assert!(result_str.contains("A"));
        assert!(result_str.contains("C"));
        assert!(!result_str.contains("B"));
        // A must appear before C
        let pos_a = result_str.find('A').unwrap();
        let pos_c = result_str.find('C').unwrap();
        assert!(pos_a < pos_c);
    }

    #[test]
    fn extract_empty_indices_returns_empty() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>"#;
        let result = extract_paragraphs_xml(xml, &[]).unwrap();
        assert!(result.is_empty());
    }

    // ── insert_paragraphs ─────────────────────────────────────────────────────

    #[test]
    fn insert_before_first_paragraph() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Original</w:t></w:r></w:p></w:body></w:document>"#;
        let new_xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:r><w:t>Inserted</w:t></w:r></w:p>"#;

        let result = insert_paragraphs(xml, 0, new_xml).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("Inserted"));
        assert!(result_str.contains("Original"));
        // Inserted must come before Original
        let pos_ins = result_str.find("Inserted").unwrap();
        let pos_orig = result_str.find("Original").unwrap();
        assert!(
            pos_ins < pos_orig,
            "Inserted paragraph should precede Original"
        );
    }

    #[test]
    fn insert_before_middle_paragraph() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>A</w:t></w:r></w:p><w:p><w:r><w:t>B</w:t></w:r></w:p></w:body></w:document>"#;
        let new_xml = br#"<w:p xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:r><w:t>X</w:t></w:r></w:p>"#;

        let result = insert_paragraphs(xml, 1, new_xml).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        let pos_a = result_str.find(">A<").unwrap();
        let pos_x = result_str.find(">X<").unwrap();
        let pos_b = result_str.find(">B<").unwrap();
        assert!(pos_a < pos_x, "A before X");
        assert!(pos_x < pos_b, "X before B");
    }

    #[test]
    fn insert_empty_new_xml_returns_unchanged() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>"#;
        let result = insert_paragraphs(xml, 0, b"").unwrap();
        assert_eq!(result, xml.to_vec());
    }
}

// ── Table-row XML primitives ──────────────────────────────────────────────────
//
// These three functions mirror their <w:p> counterparts above, operating on
// <w:tr> boundaries instead. Since <w:tr> elements are always direct children
// of <w:tbl> (never nested inside each other), depth tracking is simpler: a
// row counter increments on every top-level <w:tr> open and the suppression /
// capture flag toggles at depth 0 only.

/// Extract the raw XML bytes of specific `<w:tr>` elements by index.
///
/// Streams the document XML and collects only the `<w:tr>` elements whose
/// 0-based document-order index is listed in `indices`. The returned bytes are
/// a sequence of well-formed `<w:tr>...</w:tr>` fragments suitable for cloning
/// inside a row loop expansion.
///
/// # Errors
///
/// Returns `XmlError::Malformed` if the XML is not well-formed.
pub(crate) fn extract_rows_xml(xml: &[u8], indices: &[usize]) -> Result<Vec<u8>> {
    if indices.is_empty() {
        return Ok(Vec::new());
    }

    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;

    let mut out = Vec::new();
    let mut writer = Writer::new(Cursor::new(&mut out));

    let mut row_counter: usize = 0;
    // Some(depth) while capturing; depth tracks nested <w:tr> if they ever
    // appear (they shouldn't in valid OOXML, but be defensive).
    let mut capturing: Option<usize> = None;
    let mut buf = Vec::new();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|source| XmlError::Malformed {
                part: "row extraction".to_string(),
                source,
            })?;

        match &event {
            Event::Start(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "tr") {
                    if let Some(depth) = capturing.as_mut() {
                        *depth += 1;
                    } else if indices.contains(&row_counter) {
                        capturing = Some(0);
                        row_counter += 1;
                    } else {
                        row_counter += 1;
                    }
                }
                if capturing.is_some() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "row extraction".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::Empty(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "tr") && capturing.is_none() {
                    if indices.contains(&row_counter) {
                        writer.write_event(event).map_err(|e| XmlError::Malformed {
                            part: "row extraction".to_string(),
                            source: e.into(),
                        })?;
                    }
                    row_counter += 1;
                    buf.clear();
                    continue;
                }
                if capturing.is_some() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "row extraction".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::End(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "tr") {
                    match capturing.as_mut() {
                        Some(depth) if *depth > 0 => {
                            *depth -= 1;
                            writer.write_event(event).map_err(|e| XmlError::Malformed {
                                part: "row extraction".to_string(),
                                source: e.into(),
                            })?;
                        }
                        Some(_) => {
                            writer.write_event(event).map_err(|e| XmlError::Malformed {
                                part: "row extraction".to_string(),
                                source: e.into(),
                            })?;
                            capturing = None;
                        }
                        None => {}
                    }
                } else if capturing.is_some() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "row extraction".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::Eof => break,
            other => {
                if capturing.is_some() {
                    writer
                        .write_event(other.clone())
                        .map_err(|e| XmlError::Malformed {
                            part: "row extraction".to_string(),
                            source: e.into(),
                        })?;
                }
            }
        }

        buf.clear();
    }

    drop(writer);
    Ok(out)
}

/// Remove entire `<w:tr>` elements from XML by row index.
///
/// Streams the XML event-by-event, suppressing all events that belong to rows
/// whose 0-based document-order index is listed in `indices`. All other events
/// are forwarded unchanged.
///
/// # Parameters
///
/// - `xml`     — Raw XML bytes of the document part.
/// - `indices` — **Sorted, deduplicated** list of row indices to delete.
///   (Use `RenderPlan::row_removals()` which guarantees this.)
///
/// # Errors
///
/// Returns `XmlError::Malformed` if the XML is not well-formed.
pub(crate) fn remove_rows(xml: &[u8], indices: &[usize]) -> Result<Vec<u8>> {
    if indices.is_empty() {
        return Ok(xml.to_vec());
    }

    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;

    let mut writer = Writer::new(Cursor::new(Vec::new()));

    let mut row_counter: usize = 0;
    let mut suppressing: Option<usize> = None;
    let mut buf = Vec::new();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|source| XmlError::Malformed {
                part: "row removal".to_string(),
                source,
            })?;

        match &event {
            Event::Start(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "tr") {
                    if let Some(depth) = suppressing.as_mut() {
                        *depth += 1;
                    } else if indices.contains(&row_counter) {
                        suppressing = Some(0);
                        row_counter += 1;
                        buf.clear();
                        continue;
                    } else {
                        row_counter += 1;
                    }
                }
                if suppressing.is_none() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "row removal".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::Empty(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "tr") && suppressing.is_none() {
                    if indices.contains(&row_counter) {
                        row_counter += 1;
                        buf.clear();
                        continue;
                    }
                    row_counter += 1;
                }
                if suppressing.is_none() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "row removal".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::End(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "tr") {
                    match suppressing.as_mut() {
                        Some(depth) if *depth > 0 => {
                            *depth -= 1;
                        }
                        Some(_) => {
                            suppressing = None;
                            buf.clear();
                            continue;
                        }
                        None => {}
                    }
                }
                if suppressing.is_none() {
                    writer.write_event(event).map_err(|e| XmlError::Malformed {
                        part: "row removal".to_string(),
                        source: e.into(),
                    })?;
                }
            }
            Event::Eof => break,
            other => {
                if suppressing.is_none() {
                    writer
                        .write_event(other.clone())
                        .map_err(|e| XmlError::Malformed {
                            part: "row removal".to_string(),
                            source: e.into(),
                        })?;
                }
            }
        }

        buf.clear();
    }

    Ok(writer.into_inner().into_inner())
}

/// Insert raw XML bytes immediately before the `<w:tr>` at `before_index`.
///
/// Streams the document XML and splices `new_xml` (a sequence of `<w:tr>`
/// fragments) in front of the row at the given 0-based index. All other events
/// are forwarded unchanged.
///
/// # Errors
///
/// Returns `XmlError::Malformed` if the XML is not well-formed.
pub(crate) fn insert_rows(xml: &[u8], before_index: usize, new_xml: &[u8]) -> Result<Vec<u8>> {
    if new_xml.is_empty() {
        return Ok(xml.to_vec());
    }

    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;

    let mut writer = Writer::new(Vec::<u8>::new());

    let mut row_counter: usize = 0;
    // Tracks whether we are inside a <w:tr> so nested rows (defensive) are not
    // double-counted. In practice OOXML never nests <w:tr> inside <w:tr>.
    let mut nesting: usize = 0;
    let mut inserted = false;
    let mut buf = Vec::new();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|source| XmlError::Malformed {
                part: "row insertion".to_string(),
                source,
            })?;

        match &event {
            Event::Start(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "tr") {
                    if nesting == 0 && row_counter == before_index && !inserted {
                        writer.get_mut().extend_from_slice(new_xml);
                        inserted = true;
                    }
                    if nesting == 0 {
                        row_counter += 1;
                    }
                    nesting += 1;
                }
                writer.write_event(event).map_err(|e| XmlError::Malformed {
                    part: "row insertion".to_string(),
                    source: e.into(),
                })?;
            }
            Event::Empty(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "tr") && nesting == 0 {
                    if row_counter == before_index && !inserted {
                        writer.get_mut().extend_from_slice(new_xml);
                        inserted = true;
                    }
                    row_counter += 1;
                }
                writer.write_event(event).map_err(|e| XmlError::Malformed {
                    part: "row insertion".to_string(),
                    source: e.into(),
                })?;
            }
            Event::End(e) => {
                let name = e.name();
                let name_str = std::str::from_utf8(name.as_ref()).unwrap_or("");

                if is_w_element(name_str, "tr") && nesting > 0 {
                    nesting -= 1;
                }
                writer.write_event(event).map_err(|e| XmlError::Malformed {
                    part: "row insertion".to_string(),
                    source: e.into(),
                })?;
            }
            Event::Eof => break,
            other => {
                writer
                    .write_event(other.clone())
                    .map_err(|e| XmlError::Malformed {
                        part: "row insertion".to_string(),
                        source: e.into(),
                    })?;
            }
        }

        buf.clear();
    }

    Ok(writer.into_inner())
}

// ── Tests for row primitives ──────────────────────────────────────────────────

#[cfg(test)]
mod row_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    /// Minimal table XML: one <w:tbl> containing three <w:tr> rows.
    fn three_row_table() -> Vec<u8> {
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>Row0</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>Row1</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>Row2</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#.to_vec()
    }

    // ── extract_rows_xml ──────────────────────────────────────────────────────

    #[test]
    fn extract_single_row() {
        let result = extract_rows_xml(&three_row_table(), &[1]).unwrap();
        let s = String::from_utf8_lossy(&result);
        assert!(s.contains("Row1"), "should extract middle row");
        assert!(!s.contains("Row0"), "should not include first row");
        assert!(!s.contains("Row2"), "should not include last row");
    }

    #[test]
    fn extract_multiple_rows_preserves_order() {
        let result = extract_rows_xml(&three_row_table(), &[0, 2]).unwrap();
        let s = String::from_utf8_lossy(&result);
        assert!(s.contains("Row0"));
        assert!(s.contains("Row2"));
        assert!(!s.contains("Row1"));
        assert!(s.find("Row0").unwrap() < s.find("Row2").unwrap());
    }

    #[test]
    fn extract_empty_indices_returns_empty() {
        let result = extract_rows_xml(&three_row_table(), &[]).unwrap();
        assert!(result.is_empty());
    }

    // ── remove_rows ───────────────────────────────────────────────────────────

    #[test]
    fn remove_first_row() {
        let result = remove_rows(&three_row_table(), &[0]).unwrap();
        let s = String::from_utf8_lossy(&result);
        assert!(!s.contains("Row0"), "first row should be removed");
        assert!(s.contains("Row1"));
        assert!(s.contains("Row2"));
    }

    #[test]
    fn remove_middle_row() {
        let result = remove_rows(&three_row_table(), &[1]).unwrap();
        let s = String::from_utf8_lossy(&result);
        assert!(s.contains("Row0"));
        assert!(!s.contains("Row1"), "middle row should be removed");
        assert!(s.contains("Row2"));
    }

    #[test]
    fn remove_multiple_rows() {
        let result = remove_rows(&three_row_table(), &[0, 2]).unwrap();
        let s = String::from_utf8_lossy(&result);
        assert!(!s.contains("Row0"));
        assert!(s.contains("Row1"));
        assert!(!s.contains("Row2"));
    }

    #[test]
    fn remove_rows_empty_indices_returns_unchanged() {
        let xml = three_row_table();
        let result = remove_rows(&xml, &[]).unwrap();
        assert_eq!(result, xml);
    }

    // ── insert_rows ───────────────────────────────────────────────────────────

    #[test]
    fn insert_before_first_row() {
        let xml = three_row_table();
        let new_row = br#"<w:tr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:tc><w:p><w:r><w:t>New</w:t></w:r></w:p></w:tc></w:tr>"#;
        let result = insert_rows(&xml, 0, new_row).unwrap();
        let s = String::from_utf8_lossy(&result);
        assert!(s.contains("New"));
        assert!(s.find("New").unwrap() < s.find("Row0").unwrap());
    }

    #[test]
    fn insert_before_middle_row() {
        let xml = three_row_table();
        let new_row = br#"<w:tr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:tc><w:p><w:r><w:t>X</w:t></w:r></w:p></w:tc></w:tr>"#;
        let result = insert_rows(&xml, 1, new_row).unwrap();
        let s = String::from_utf8_lossy(&result);
        let p0 = s.find("Row0").unwrap();
        let px = s.find(">X<").unwrap();
        let p1 = s.find("Row1").unwrap();
        assert!(p0 < px, "Row0 before X");
        assert!(px < p1, "X before Row1");
    }

    #[test]
    fn insert_empty_new_xml_returns_unchanged() {
        let xml = three_row_table();
        let result = insert_rows(&xml, 0, b"").unwrap();
        assert_eq!(result, xml);
    }
}
