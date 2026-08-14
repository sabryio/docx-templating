//! Inline text replacement rendering.
//!
//! Handles replacing text within existing XML nodes based on the render plan.

use crate::engine::TextReplacement;
use crate::xml::text_plane::TextPlane;
use crate::Result;
use std::collections::HashMap;

/// Apply text replacements to XML.
///
/// Converts offset-based replacements to node-based replacements and applies them
/// to the XML using the text plane mapping.
///
/// Multiple replacements that fall within the same `<w:t>` node are handled
/// correctly by applying them all against the **original** node text (from the
/// TextPlane snapshot), working from the rightmost replacement to the leftmost so
/// that earlier offsets remain valid as text is inserted/removed.
pub(crate) fn apply_text_replacements(
    xml: &[u8],
    replacements: &[&TextReplacement],
    text_plane: &TextPlane,
    part_name: &str,
) -> Result<Vec<u8>> {
    // Start with a snapshot of each node's original text.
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
    // We work against the ORIGINAL node text (captured above) not the
    // incrementally-mutated one.

    // Collect (node_id, node_start_offset, node_end_offset, replacement_text) tuples.
    let mut per_node: HashMap<usize, Vec<(usize, usize, String)>> = HashMap::new();

    for text_repl in replacements {
        let nodes = text_plane.nodes_in_range(text_repl.start, text_repl.end);

        for (i, &node_id) in nodes.iter().enumerate() {
            let fragment = &text_plane.fragments[node_id];
            let replace_start_in_text = text_repl.start.max(fragment.start);
            let replace_end_in_text = text_repl.end.min(fragment.end);
            let node_start_offset = replace_start_in_text - fragment.start;
            let node_end_offset = replace_end_in_text - fragment.start;

            // First node in a multi-node span gets the replacement text; others are cleared.
            let replacement_text = if i == 0 {
                // XML-escape the replacement value.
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
        // Sort descending by start offset so each edit doesn't shift later ones.
        edits.sort_unstable_by_key(|b| std::cmp::Reverse(b.0));

        let original = node_texts.get(&node_id).unwrap().clone();
        let mut result = original;

        for (start, end, replacement) in edits {
            // Safety: the offsets were computed against the original text and
            // we process them highest-first, so they never overlap after sorting.
            if end <= result.len() && start <= end {
                result.replace_range(start..end, &replacement);
            }
        }

        node_texts.insert(node_id, result);
    }

    crate::xml::rewriter::apply_replacements(xml, &node_texts, part_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::TextReplacement;

    #[test]
    fn apply_simple_replacement() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello {{name}}!</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let replacement = TextReplacement::new(6, 14, "Ada".to_string());
        let replacements = vec![&replacement];

        let result = apply_text_replacements(xml, &replacements, &text_plane, "test").unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("Hello Ada!"));
    }
}
