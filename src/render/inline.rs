//! Inline text replacement rendering.
//!
//! Handles replacing text within existing XML nodes based on the render plan.

use crate::Result;
use crate::engine::TextReplacement;
use crate::options::LineBreakPolicy;
use crate::xml::text_plane::TextPlane;
use std::collections::HashMap;

/// Apply text replacements to XML.
///
/// Converts offset-based replacements to node-based replacements and applies
/// them to the XML using the text plane mapping.
///
/// Multiple replacements that fall within the same `<w:t>` node are handled
/// correctly by applying them all against the **original** node text (from the
/// TextPlane snapshot), working from the rightmost replacement to the leftmost
/// so that earlier offsets remain valid as text is inserted/removed.
///
/// When `policy` is [`LineBreakPolicy::SplitParagraph`] and a resolved value
/// contains `\n`, the containing `<w:p>` is split into N paragraphs after the
/// standard rewrite pass. Splits are applied in reverse node-ID order so that
/// earlier paragraph boundaries are not disturbed by later splits.
pub(crate) fn apply_text_replacements(
    xml: &[u8],
    replacements: &[&TextReplacement],
    text_plane: &TextPlane,
    policy: LineBreakPolicy,
    preserve_whitespace: bool,
    part_name: &str,
) -> Result<Vec<u8>> {
    // Build a snapshot of each node's original text.
    let mut node_texts: HashMap<usize, String> = text_plane
        .fragments
        .iter()
        .enumerate()
        .map(|(id, frag)| (id, text_plane.text[frag.start..frag.end].to_string()))
        .collect();

    // Group replacements by node, preserving per-replacement details.
    // A replacement may span multiple nodes; for multi-node replacements the
    // full replacement text goes into the first node and the rest are emptied.
    //
    // Within each node, apply replacements in **reverse offset order** so that
    // earlier replacements in the same node don't invalidate later ones.
    let mut per_node: HashMap<usize, Vec<(usize, usize, String)>> = HashMap::new();

    for text_repl in replacements {
        let nodes = text_plane.nodes_in_range(text_repl.start, text_repl.end);

        for (i, &node_id) in nodes.iter().enumerate() {
            let fragment = &text_plane.fragments[node_id];
            let replace_start_in_text = text_repl.start.max(fragment.start);
            let replace_end_in_text = text_repl.end.min(fragment.end);
            let node_start_offset = replace_start_in_text - fragment.start;
            let node_end_offset = replace_end_in_text - fragment.start;

            // First node in a multi-node span gets the replacement text; others cleared.
            let replacement_text = if i == 0 {
                crate::xml::escape::escape_text(&text_repl.replacement).to_string()
            } else {
                String::new()
            };

            per_node.entry(node_id).or_default().push((
                node_start_offset,
                node_end_offset,
                replacement_text,
            ));
        }
    }

    // Apply all replacements for each node to the original text, highest offset first.
    for (node_id, mut edits) in per_node {
        edits.sort_unstable_by_key(|b| std::cmp::Reverse(b.0));

        let original = node_texts
            .get(&node_id)
            .ok_or(crate::xml::XmlError::NodeNotFound { node_id })?
            .clone();
        let mut result = original;

        for (start, end, replacement) in edits {
            if end <= result.len() && start <= end {
                result.replace_range(start..end, &replacement);
            }
        }

        node_texts.insert(node_id, result);
    }

    // ── Rewrite pass ──────────────────────────────────────────────────────────
    // For InsertWordBreak: rewriter.rs handles \n inline — pass the full map.
    // For SplitParagraph: rewriter.rs never sees \n; we strip them out of the
    // map (replacing with the first segment only) so the standard rewrite
    // produces valid XML, then apply paragraph splits afterwards.

    let (rewrite_map, split_nodes) = if policy == LineBreakPolicy::SplitParagraph {
        partition_multiline_nodes(node_texts)
    } else {
        // InsertWordBreak: pass everything to rewriter as-is.
        (
            node_texts
                .iter()
                .map(|(&id, v)| (id, v.clone()))
                .collect::<HashMap<usize, String>>(),
            Vec::new(),
        )
    };

    let mut result = crate::xml::rewriter::apply_replacements(
        xml,
        &rewrite_map,
        policy,
        preserve_whitespace,
        part_name,
    )?;

    // ── SplitParagraph post-pass ───────────────────────────────────────────────
    // Process splits in descending node_id order. Because each split replaces
    // exactly one <w:p> with N paragraphs, and later node IDs correspond to
    // later paragraphs in document order, processing highest-first ensures that
    // byte offsets of earlier (lower-ID) nodes are not disturbed.
    //
    // After each split the XML grows, but split_paragraph_at_newlines rescans
    // from scratch, so stale offsets are never an issue.
    let mut sorted_splits = split_nodes;
    sorted_splits.sort_unstable_by_key(|(id, _)| std::cmp::Reverse(*id));

    for (node_id, replacement) in sorted_splits {
        result = crate::xml::paragraph_splitter::split_paragraph_at_newlines(
            &result,
            node_id,
            &replacement,
            preserve_whitespace,
            part_name,
        )?;
    }

    Ok(result)
}

/// Separate `node_texts` into:
/// - a rewrite map where multi-line values are replaced by their first segment
///   (so `apply_replacements` produces well-formed XML without newlines), and
/// - a list of `(node_id, full_escaped_replacement)` pairs for nodes that need
///   paragraph splitting.
///
/// Single-line nodes pass through to the rewrite map unchanged.
fn partition_multiline_nodes(
    node_texts: HashMap<usize, String>,
) -> (HashMap<usize, String>, Vec<(usize, String)>) {
    let mut rewrite_map = HashMap::with_capacity(node_texts.len());
    let mut split_nodes: Vec<(usize, String)> = Vec::new();

    for (node_id, text) in node_texts {
        if text.contains('\n') {
            // The rewrite map gets the first segment so the surrounding XML stays
            // valid; split_paragraph_at_newlines will replace that paragraph
            // entirely with the full multi-segment version.
            let first_segment = text.split('\n').next().unwrap_or("").to_string();
            rewrite_map.insert(node_id, first_segment);
            split_nodes.push((node_id, text));
        } else {
            rewrite_map.insert(node_id, text);
        }
    }

    (rewrite_map, split_nodes)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::engine::TextReplacement;
    use crate::options::LineBreakPolicy;

    // ── InsertWordBreak ───────────────────────────────────────────────────────

    #[test]
    fn apply_simple_replacement() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello {{name}}!</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let replacement = TextReplacement::new(6, 14, "Ada".to_string());
        let replacements = vec![&replacement];

        let result = apply_text_replacements(
            xml,
            &replacements,
            &text_plane,
            LineBreakPolicy::InsertWordBreak,
            true,
            "test",
        )
        .unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("Hello Ada!"));
    }

    #[test]
    fn insert_word_break_emits_br_elements() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{value}}</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let replacement = TextReplacement::new(0, 9, "line1\nline2".to_string());
        let replacements = vec![&replacement];

        let result = apply_text_replacements(
            xml,
            &replacements,
            &text_plane,
            LineBreakPolicy::InsertWordBreak,
            true,
            "test",
        )
        .unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("line1"));
        assert!(result_str.contains("line2"));
        assert!(result_str.contains(r#"w:type="textWrapping""#));
        // Still one <w:p> — no paragraph split.
        assert_eq!(result_str.matches("<w:p").count(), 1);
    }

    #[test]
    fn insert_word_break_crlf_normalised() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let replacement = TextReplacement::new(0, 5, "a\r\nb".to_string());
        let replacements = vec![&replacement];

        let result = apply_text_replacements(
            xml,
            &replacements,
            &text_plane,
            LineBreakPolicy::InsertWordBreak,
            true,
            "test",
        )
        .unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert_eq!(result_str.matches("w:br").count(), 1);
    }

    // ── SplitParagraph ────────────────────────────────────────────────────────

    #[test]
    fn split_paragraph_produces_two_paragraphs() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{name}}</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let replacement = TextReplacement::new(0, 8, "Alice\nBob".to_string());
        let replacements = vec![&replacement];

        let result = apply_text_replacements(
            xml,
            &replacements,
            &text_plane,
            LineBreakPolicy::SplitParagraph,
            true,
            "test",
        )
        .unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert_eq!(
            result_str.matches("<w:p").count(),
            2,
            "expected two paragraphs"
        );
        assert!(result_str.contains("Alice"));
        assert!(result_str.contains("Bob"));
    }

    #[test]
    fn split_paragraph_three_lines() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{x}}</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let replacement = TextReplacement::new(0, 5, "X\nY\nZ".to_string());
        let replacements = vec![&replacement];

        let result = apply_text_replacements(
            xml,
            &replacements,
            &text_plane,
            LineBreakPolicy::SplitParagraph,
            true,
            "test",
        )
        .unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert_eq!(result_str.matches("<w:p").count(), 3);
    }

    #[test]
    fn split_paragraph_no_newline_stays_single() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{x}}</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let replacement = TextReplacement::new(0, 5, "plain".to_string());
        let replacements = vec![&replacement];

        let result = apply_text_replacements(
            xml,
            &replacements,
            &text_plane,
            LineBreakPolicy::SplitParagraph,
            true,
            "test",
        )
        .unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert_eq!(result_str.matches("<w:p").count(), 1);
        assert!(result_str.contains("plain"));
    }

    #[test]
    fn split_paragraph_surrounding_paragraphs_preserved() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>intro</w:t></w:r></w:p><w:p><w:r><w:t>{{name}}</w:t></w:r></w:p><w:p><w:r><w:t>outro</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        // node 0 = "intro", node 1 = "{{name}}", node 2 = "outro"
        let replacement = TextReplacement::new(5, 13, "A\nB".to_string());
        let replacements = vec![&replacement];

        let result = apply_text_replacements(
            xml,
            &replacements,
            &text_plane,
            LineBreakPolicy::SplitParagraph,
            true,
            "test",
        )
        .unwrap();
        let result_str = String::from_utf8_lossy(&result);

        // intro + A + B + outro = 4
        assert_eq!(result_str.matches("<w:p").count(), 4);
        assert!(result_str.contains("intro"));
        assert!(result_str.contains("outro"));
    }
}
