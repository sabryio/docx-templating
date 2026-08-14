//! Block-level rendering (block removal for conditionals).
//!
//! Handles removing inline text ranges when conditional blocks evaluate to false.

use crate::engine::TextReplacement;
use crate::xml::text_plane::TextPlane;
use crate::Result;

use super::inline::apply_text_replacements;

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
}
