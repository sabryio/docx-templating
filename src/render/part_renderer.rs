//! Part rendering orchestration.
//!
//! Coordinates inline text replacements and block-level operations.

use crate::engine::RenderPlan;
use crate::xml::text_plane::TextPlane;
use crate::Result;

use super::{block::remove_paragraph_blocks, inline::apply_text_replacements};

/// Render a document part by applying the render plan.
///
/// This orchestrates both inline text replacements (variable substitutions)
/// and block-level operations (removing template syntax for conditionals).
///
/// # Order of Operations
///
/// 1. **Block removals** are applied first (removes `{% if %}...{% endif %}` tags)
/// 2. **Text replacement offsets** are adjusted to account for removed text
/// 3. **Text replacements** are applied (variable substitutions)
///
/// # Offset Adjustment Strategy
///
/// When block removals are applied before text replacements, character offsets
/// change. For example:
///
/// ```text
/// Before: "Hello {% if show %}{{name}}{% endif %}!"
///          ^^^^^^              ^^^^^^^^
///          0-5                 24-32 (variable offset)
///
/// After block removal: "Hello {{name}}!"
///                       ^^^^^^ ^^^^^^^^
///                       0-5    6-14 (adjusted offset)
/// ```
///
/// The `adjust_replacement_offsets()` function recalculates offsets by subtracting
/// the total length of all block removals that occurred before each replacement.
///
/// # Technical Debt
///
/// This implementation uses double text-plane extraction for correctness. Future
/// optimization (Phase 7+) could use single-pass rendering with real-time offset tracking.
pub(crate) fn render_part(
    xml: &[u8],
    plan: &RenderPlan,
    text_plane: &TextPlane,
) -> Result<Vec<u8>> {
    // Separate operations by type
    let text_replacements = plan.text_replacements();
    let block_removals = plan.block_removals();

    // Apply block removals FIRST (remove template tags for conditionals)
    let mut result = if !block_removals.is_empty() {
        remove_paragraph_blocks(xml, &block_removals, text_plane)?
    } else {
        xml.to_vec()
    };

    // Adjust text replacement offsets if block removals occurred
    if !text_replacements.is_empty() {
        let adjusted_replacements = if !block_removals.is_empty() {
            adjust_replacement_offsets(&text_replacements, &block_removals)
        } else {
            text_replacements.iter().map(|r| (*r).clone()).collect()
        };

        // Extract fresh text plane and apply adjusted replacements
        let updated_text_plane = crate::xml::text_plane::extract_text_plane(&result)?;
        let adjusted_refs: Vec<&crate::engine::TextReplacement> =
            adjusted_replacements.iter().collect();
        result = apply_text_replacements(
            &result,
            &adjusted_refs,
            &updated_text_plane,
            &plan.part_name,
        )?;
    }

    Ok(result)
}

/// Adjust text replacement offsets to account for block removals.
///
/// When block removals are applied before text replacements, the character offsets
/// change. This function recalculates the correct offsets.
fn adjust_replacement_offsets(
    replacements: &[&crate::engine::TextReplacement],
    removals: &[(usize, usize)],
) -> Vec<crate::engine::TextReplacement> {
    use crate::engine::TextReplacement;

    replacements
        .iter()
        .map(|repl| {
            // Calculate how much text was removed before this replacement's start position
            let offset_shift: usize = removals
                .iter()
                .filter(|(_, end)| *end <= repl.start)
                .map(|(start, end)| end - start)
                .sum();

            // Create new replacement with adjusted offsets
            TextReplacement::new(
                repl.start - offset_shift,
                repl.end - offset_shift,
                repl.replacement.clone(),
            )
        })
        .collect()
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
        // Remove "Keep " (0-5), keep "this" (5-9)
        plan.add_block_removal(0, 5);

        let result = render_part(xml, &plan, &text_plane).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("this"), "Should contain 'this'");
        assert!(!result_str.contains("Keep"), "Should NOT contain 'Keep'");
    }
}
