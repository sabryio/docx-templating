//! Part rendering orchestration.
//!
//! Coordinates inline text replacements and block-level operations.

use crate::engine::RenderPlan;
use crate::xml::text_plane::TextPlane;
use crate::Result;

use super::{block::remove_paragraph_blocks, inline::apply_text_replacements};

/// Render a document part by applying the render plan.
///
/// This orchestrates both inline text replacements and block-level operations
/// (paragraph removal for conditionals).
pub(crate) fn render_part(
    xml: &[u8],
    plan: &RenderPlan,
    text_plane: &TextPlane,
) -> Result<Vec<u8>> {
    // Separate operations by type
    let text_replacements = plan.text_replacements();
    let block_removals = plan.block_removals();

    // Apply text replacements first
    let mut result = apply_text_replacements(xml, &text_replacements, text_plane, &plan.part_name)?;

    // Then apply block removals (Phase 6: placeholder implementation)
    if !block_removals.is_empty() {
        result = remove_paragraph_blocks(&result, &block_removals, text_plane)?;
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{RenderPlan, TextReplacement};

    #[test]
    fn render_with_text_replacement() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello {{name}}!</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let mut plan = RenderPlan::new("test".to_string());
        plan.add_replacement(TextReplacement::new(6, 14, "Ada".to_string()));

        let result = render_part(xml, &plan, &text_plane).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("Hello Ada!"));
    }

    #[test]
    fn render_with_block_removal() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Keep this</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let mut plan = RenderPlan::new("test".to_string());
        plan.add_block_removal(0, 10);

        // Block removal not yet implemented, so this should just pass through
        let result = render_part(xml, &plan, &text_plane).unwrap();
        assert!(!result.is_empty());
    }
}
