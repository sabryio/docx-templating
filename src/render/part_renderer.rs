//! Part rendering orchestration.
//!
//! Coordinates loop expansion, inline text replacements, and block-level
//! operations.

use crate::engine::RenderPlan;
use crate::options::TemplateOptions;
use crate::xml::text_plane::TextPlane;
use crate::Result;

use super::{
    block::{remove_paragraph_blocks, remove_paragraphs, remove_rows},
    inline::apply_text_replacements,
    loop_renderer::{apply_loop_expansions, apply_table_row_loop_expansions},
};

/// Render a document part by applying the render plan.
///
/// # Order of Operations
///
/// 0. **Loop expansions** — paragraph loops then table-row loops.  Both change
///    element counts so a fresh `TextPlane` is extracted after this step.
/// 1. **Paragraph/row removals** — delete entire `<w:p>` or `<w:tr>` elements
///    (multi-paragraph/row conditional blocks).
/// 2. **Block removals** — erase inline template tag text within paragraphs
///    (single-paragraph conditionals, or mixed tag+content paragraphs).
/// 3. **Offset adjustment** — recalculate variable replacement offsets to
///    account for any text removed in step 2.
/// 4. **Text replacements** — substitute `{{variable}}` placeholders with
///    their resolved values.
pub(crate) fn render_part(
    xml: &[u8],
    plan: &RenderPlan,
    text_plane: &TextPlane,
    options: &TemplateOptions,
) -> Result<Vec<u8>> {
    let loop_expansions = plan.loop_expansions();
    let row_loop_expansions = plan.table_row_loop_expansions();

    // ── Step 0: loop expansion ────────────────────────────────────────────────
    // Paragraph loops run first, then row loops. Both change element counts so
    // we re-extract TextPlane once after both complete.
    let (result, working_plane): (Vec<u8>, std::borrow::Cow<TextPlane>) =
        if !loop_expansions.is_empty() || !row_loop_expansions.is_empty() {
            let mut xml_after = xml.to_vec();
            if !loop_expansions.is_empty() {
                xml_after =
                    apply_loop_expansions(&xml_after, &loop_expansions, options, &plan.part_name)?;
            }
            if !row_loop_expansions.is_empty() {
                xml_after = apply_table_row_loop_expansions(
                    &xml_after,
                    &row_loop_expansions,
                    options,
                    &plan.part_name,
                )?;
            }
            let fresh_plane = crate::xml::text_plane::extract_text_plane(&xml_after)?;
            (xml_after, std::borrow::Cow::Owned(fresh_plane))
        } else {
            (xml.to_vec(), std::borrow::Cow::Borrowed(text_plane))
        };

    let text_replacements = plan.text_replacements();
    let block_removals = plan.block_removals();
    let para_removals = plan.paragraph_removals();
    let row_removals = plan.row_removals();

    // ── Step 1: element-level removal ────────────────────────────────────────
    // Row removals run before paragraph removals: rows contain paragraphs, so
    // removing a row first avoids stale paragraph indices inside removed rows.
    let (mut result, working_plane): (Vec<u8>, std::borrow::Cow<TextPlane>) =
        if !row_removals.is_empty() || !para_removals.is_empty() {
            let mut xml_after = result;
            if !row_removals.is_empty() {
                xml_after = remove_rows(&xml_after, &row_removals)?;
            }
            if !para_removals.is_empty() {
                xml_after = remove_paragraphs(&xml_after, &para_removals)?;
            }
            let fresh_plane = crate::xml::text_plane::extract_text_plane(&xml_after)?;
            (xml_after, std::borrow::Cow::Owned(fresh_plane))
        } else {
            (result, working_plane)
        };

    // ── Step 2: inline block removal ─────────────────────────────────────────
    if !block_removals.is_empty() {
        result = remove_paragraph_blocks(&result, &block_removals, &working_plane)?;
    }

    // ── Steps 3–4: variable substitution ─────────────────────────────────────
    if !text_replacements.is_empty() {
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

        // Also account for any text covered by removed rows.
        let row_text_removed: Vec<(usize, usize)> = if !row_removals.is_empty() {
            text_plane
                .boundaries_row
                .iter()
                .filter(|r| row_removals.contains(&r.index))
                .map(|r| (r.text_start, r.text_end))
                .collect()
        } else {
            Vec::new()
        };

        let mut all_removals: Vec<(usize, usize)> = para_text_removed;
        all_removals.extend_from_slice(&row_text_removed);
        all_removals.extend_from_slice(&block_removals);
        all_removals.sort_unstable_by_key(|r| r.0);

        let adjusted_replacements = if !all_removals.is_empty() {
            adjust_replacement_offsets(&text_replacements, &all_removals)
        } else {
            text_replacements.iter().map(|r| (*r).clone()).collect()
        };

        let updated_plane = crate::xml::text_plane::extract_text_plane(&result)?;
        let adjusted_refs: Vec<&crate::engine::TextReplacement> =
            adjusted_replacements.iter().collect();
        result = apply_text_replacements(
            &result,
            &adjusted_refs,
            &updated_plane,
            options.line_break_policy,
            options.preserve_whitespace,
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
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::engine::{RenderPlan, TextReplacement};
    use crate::options::TemplateOptions;

    fn default_opts() -> TemplateOptions {
        TemplateOptions::default()
    }

    #[test]
    fn render_with_text_replacement() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello {{name}}!</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let mut plan = RenderPlan::new("test".to_string());
        plan.add_replacement(TextReplacement::new(6, 14, "Ada".to_string()));

        let result = render_part(xml, &plan, &text_plane, &default_opts()).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("Hello Ada!"));
    }

    #[test]
    fn render_with_block_removal() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Keep this</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let mut plan = RenderPlan::new("test".to_string());
        plan.add_block_removal(0, 5);

        let result = render_part(xml, &plan, &text_plane, &default_opts()).unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("this"), "Should contain 'this'");
        assert!(!result_str.contains("Keep"), "Should NOT contain 'Keep'");
    }

    #[test]
    fn render_with_paragraph_removal() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if x %}</w:t></w:r></w:p><w:p><w:r><w:t>Body text</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
        let text_plane = crate::xml::text_plane::extract_text_plane(xml).unwrap();

        let mut plan = RenderPlan::new("test".to_string());
        plan.add_paragraph_removal(vec![0, 2]);

        let result = render_part(xml, &plan, &text_plane, &default_opts()).unwrap();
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
