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
pub(crate) fn apply_text_replacements(
    xml: &[u8],
    replacements: &[&TextReplacement],
    text_plane: &TextPlane,
    part_name: &str,
) -> Result<Vec<u8>> {
    // Convert offset-based replacements to node-based replacements
    let mut node_texts: HashMap<usize, String> = HashMap::new();

    // Start by getting the original text for each node
    for (node_id, fragment) in text_plane.fragments.iter().enumerate() {
        let original_text = &text_plane.text[fragment.start..fragment.end];
        node_texts.insert(node_id, original_text.to_string());
    }

    // Apply each replacement to the affected nodes
    for text_repl in replacements {
        let nodes = text_plane.nodes_in_range(text_repl.start, text_repl.end);

        for &node_id in &nodes {
            // Find the fragment for this node
            let fragment = &text_plane.fragments[node_id];

            // Calculate the overlap between the replacement range and this fragment
            let replace_start_in_text = text_repl.start.max(fragment.start);
            let replace_end_in_text = text_repl.end.min(fragment.end);

            // Convert to offsets within the node's text
            let node_start_offset = replace_start_in_text - fragment.start;
            let node_end_offset = replace_end_in_text - fragment.start;

            // Get current node text
            let current_text = node_texts.get(&node_id).unwrap();

            // Build new text: prefix + replacement + suffix
            let prefix = &current_text[..node_start_offset];
            let suffix = &current_text[node_end_offset..];

            // For multi-node replacements, put the replacement in the first node, empty the rest
            let new_text = if nodes.len() == 1 {
                format!("{}{}{}", prefix, text_repl.replacement, suffix)
            } else {
                if node_id == nodes[0] {
                    format!("{}{}{}", prefix, text_repl.replacement, suffix)
                } else {
                    String::new()
                }
            };

            node_texts.insert(node_id, new_text);
        }
    }

    // Apply replacements to XML using existing Phase 2 infrastructure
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
