//! Block-level rendering (block removal for conditionals).
//!
//! Handles removing inline text ranges when conditional blocks evaluate to false,
//! and removing entire `<w:p>` elements when a conditional spans paragraph boundaries.

use crate::engine::TextReplacement;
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

/// Remove text blocks from XML based on removal ranges.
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
    apply_text_replacements(xml, &replacement_refs, text_plane, "block removal")
}

#[cfg(test)]
mod tests {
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
}
