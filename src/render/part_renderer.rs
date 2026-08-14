//! Part rendering orchestration.
//!
//! Coordinates inline text replacements and block-level operations.

use crate::engine::RenderPlan;
use crate::xml::text_plane::TextPlane;
use crate::Result;

use super::{
    block::{remove_paragraph_blocks, remove_paragraphs},
    inline::apply_text_replacements,
};

/// Render a document part by applying the render plan.
///
/// This orchestrates paragraph-level element removal, inline block removal,
/// and variable text replacement in the correct order.
///
/// # Order of Operations
///
/// 1. **Paragraph removals** — delete entire `<w:p>` elements (multi-paragraph
///    conditional blocks).  The `TextPlane` is re-extracted after this step
///    because the paragraph indices shift once elements are gone.
/// 2. **Block removals** — erase inline template tag text within paragraphs
///    (single-paragraph conditionals, or mixed tag+content paragraphs).
/// 3. **Offset adjustment** — recalculate variable replacement offsets to
///    account for any text removed in step 2.
/// 4. **Text replacements** — substitute `{{variable}}` placeholders with
///    their resolved values.
///
/// # Technical Debt
///
/// Steps 1–4 each re-extract the `TextPlane` independently, which means up to
/// three XML parse passes per part.  This is correct but inefficient for very
/// large documents.  A future single-pass rewrite (planned post-Phase 7) will
/// eliminate the redundant passes.
pub(crate) fn render_part(
    xml: &[u8],
    plan: &RenderPlan,
    text_plane: &TextPlane,
) -> Result<Vec<u8>> {
    let text_replacements = plan.text_replacements();
    let block_removals = plan.block_removals();
    let para_removals = plan.paragraph_removals();

    // ── Step 1: paragraph-element removal ────────────────────────────────────
    // Delete whole <w:p> elements for multi-paragraph conditional blocks.
    // After this the XML has fewer elements, so we must re-extract the plane
    // before running the inline passes.
    let (mut result, working_plane): (Vec<u8>, std::borrow::Cow<TextPlane>) =
        if !para_removals.is_empty() {
            let xml_after = remove_paragraphs(xml, &para_removals)?;
            let fresh_plane = crate::xml::text_plane::extract_text_plane(&xml_after)?;
            (xml_after, std::borrow::Cow::Owned(fresh_plane))
        } else {
            (xml.to_vec(), std::borrow::Cow::Borrowed(text_plane))
        };

    // ── Step 2: inline block removal ─────────────────────────────────────────
    // Erase template tag text within individual paragraphs.
    if !block_removals.is_empty() {
        result = remove_paragraph_blocks(&result, &block_removals, &working_plane)?;
    }

    // ── Steps 3–4: variable substitution ─────────────────────────────────────
    if !text_replacements.is_empty() {
        // Compute cumulative text removed by paragraph removals, so we can shift
        // the variable offsets (which were computed against the original text) to
        // match the post-paragraph-removal text.
        let para_text_removed: Vec<(usize, usize)> = if !para_removals.is_empty() {
            text_plane
                .boundaries
                .iter()
                .filter(|b| para_removals.contains(&b.index))
                .map(|b| (b.text_start, b.text_end))
                .collect()
        } else {
            Vec::new()
        };

        // Combine paragraph-removal text ranges with block removals so a single
        // pass over adjust_replacement_offsets shifts everything correctly.
        let mut all_removals: Vec<(usize, usize)> = para_text_removed;
        all_removals.extend_from_slice(&block_removals);
        all_removals.sort_unstable_by_key(|r| r.0);

        let adjusted_replacements = if !all_removals.is_empty() {
            adjust_replacement_offsets(&text_replacements, &all_removals)
        } else {
            text_replacements.iter().map(|r| (*r).clone()).collect()
        };

        // Re-extract a fresh plane that reflects all prior removals.
        let updated_plane = crate::xml::text_plane::extract_text_plane(&result)?;
        let adjusted_refs: Vec<&crate::engine::TextReplacement> =
            adjusted_replacements.iter().collect();
        result = apply_text_replacements(&result, &adjusted_refs, &updated_plane, &plan.part_name)?;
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

    #[test]
    fn render_with_paragraph_removal() {
        // Three paragraphs: tag, body, tag. Removing indices [0, 2] keeps only the body.
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if x %}</w:t></w:r></w:p><w:p><w:r><w:t>Body text</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let mut plan = RenderPlan::new("test".to_string());
        plan.add_paragraph_removal(vec![0, 2]);

        let result = render_part(xml, &plan, &text_plane).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(
            result_str.contains("Body text"),
            "Should keep body paragraph"
        );
        assert!(
            !result_str.contains("{% if"),
            "Should remove opening tag paragraph"
        );
        assert!(
            !result_str.contains("{% endif"),
            "Should remove closing tag paragraph"
        );
    }
}
