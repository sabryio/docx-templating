//! Part rendering orchestration.
//!
//! Coordinates loop expansion, inline text replacements, and block-level
//! operations.

use crate::engine::{LoopExpansion, RenderPlan, TableRowLoopExpansion, TextReplacement};
use crate::options::TemplateOptions;
use crate::xml::text_plane::TextPlane;
use crate::Result;
use std::borrow::Cow;

use super::{
    block::{remove_paragraph_blocks, remove_paragraphs, remove_rows},
    inline::apply_text_replacements,
    loop_renderer::{apply_loop_expansions, apply_table_row_loop_expansions},
    repair::repair_document_structure,
};

/// Render a document part by applying the render plan.
///
/// # Order of Operations
///
/// Every operation in a [`RenderPlan`] is expressed in the coordinates of the
/// *original* part: character offsets into the original [`TextPlane`], and
/// element indices as counted in the original document. The order below keeps
/// those coordinates valid for as long as possible:
///
/// 1. **Element-level removals** — delete entire `<w:p>` / `<w:tr>` elements.
///    Paragraphs are removed before rows: deleting a `<w:p>` never changes the
///    document-order index of a `<w:tr>`, so both index sets stay valid.
/// 2. **Block removals** — erase inline template tag text within paragraphs.
///    Ranges are shifted to account for step 1.
/// 3. **Text replacements** — substitute `{{variable}}` placeholders, with
///    offsets adjusted for everything removed in steps 1–2.
/// 4. **Loop expansions** — duplicate body paragraphs/rows. This is the only
///    step that changes element counts, so it runs last; expansion indices are
///    shifted for the elements removed in step 1.
/// 5. **Structural repair** — restore DOCX invariants that template output can
///    break (empty table cells, row-less tables) so Word does not rewrite the
///    document on open.
pub(crate) fn render_part(
    xml: &[u8],
    plan: &RenderPlan,
    text_plane: &TextPlane,
    options: &TemplateOptions,
) -> Result<Vec<u8>> {
    let text_replacements = plan.text_replacements();
    let block_removals = plan.block_removals();
    let para_removals = plan.paragraph_removals();
    let row_removals = plan.row_removals();
    let loop_expansions = plan.loop_expansions();
    let row_loop_expansions = plan.table_row_loop_expansions();

    // ── Step 1: element-level removal ────────────────────────────────────────
    let (mut result, plane_after_removals): (Vec<u8>, Cow<TextPlane>) =
        if para_removals.is_empty() && row_removals.is_empty() {
            (xml.to_vec(), Cow::Borrowed(text_plane))
        } else {
            let mut working = xml.to_vec();
            if !para_removals.is_empty() {
                working = remove_paragraphs(&working, &para_removals)?;
            }
            if !row_removals.is_empty() {
                working = remove_rows(&working, &row_removals)?;
            }
            let plane = crate::xml::text_plane::extract_text_plane(&working)?;
            (working, Cow::Owned(plane))
        };

    // Text ranges (original coordinates) deleted by the element removals.
    let element_removals = merge_ranges(
        para_removals
            .iter()
            .filter_map(|&i| text_plane.boundaries.get(i))
            .map(|b| (b.text_start, b.text_end))
            .chain(
                row_removals
                    .iter()
                    .filter_map(|&i| text_plane.boundaries_row.get(i))
                    .map(|r| (r.text_start, r.text_end)),
            )
            .collect(),
    );

    // ── Step 2: inline block removal ─────────────────────────────────────────
    if !block_removals.is_empty() {
        let shifted = shift_ranges(&block_removals, &element_removals);
        result = remove_paragraph_blocks(&result, &shifted, &plane_after_removals)?;
    }

    // ── Step 3: variable substitution ────────────────────────────────────────
    if !text_replacements.is_empty() {
        let mut removals = element_removals.clone();
        removals.extend_from_slice(&block_removals);
        let removals = merge_ranges(removals);

        let adjusted_replacements = adjust_replacement_offsets(&text_replacements, &removals);

        let updated_plane = crate::xml::text_plane::extract_text_plane(&result)?;
        let adjusted_refs: Vec<&TextReplacement> = adjusted_replacements.iter().collect();
        result = apply_text_replacements(
            &result,
            &adjusted_refs,
            &updated_plane,
            options.line_break_policy,
            options.preserve_whitespace,
            &plan.part_name,
        )?;
    }

    // ── Step 4: loop expansion ───────────────────────────────────────────────
    if !loop_expansions.is_empty() {
        let shifted: Vec<LoopExpansion> = loop_expansions
            .iter()
            .map(|expansion| shift_loop_expansion(expansion, &para_removals))
            .collect();
        let refs: Vec<&LoopExpansion> = shifted.iter().collect();
        result = apply_loop_expansions(&result, &refs, options, &plan.part_name)?;
    }
    if !row_loop_expansions.is_empty() {
        let shifted: Vec<TableRowLoopExpansion> = row_loop_expansions
            .iter()
            .map(|expansion| shift_row_loop_expansion(expansion, &row_removals))
            .collect();
        let refs: Vec<&TableRowLoopExpansion> = shifted.iter().collect();
        result = apply_table_row_loop_expansions(&result, &refs, options, &plan.part_name)?;
    }

    // ── Step 5: structural repair ────────────────────────────────────────────
    if !plan.operations.is_empty() {
        result = repair_document_structure(&result)?;
    }

    Ok(result)
}

/// Shift paragraph/row indices past the elements removed before them.
///
/// `indices` and `removed` are both in original document order; a removed index
/// smaller than the queried index subtracts one from it.
fn shift_indices(indices: &[usize], removed: &[usize]) -> Vec<usize> {
    indices
        .iter()
        .map(|&index| index.saturating_sub(removed.partition_point(|&r| r < index)))
        .collect()
}

/// Remap a loop expansion's paragraph indices after paragraph removals.
fn shift_loop_expansion(expansion: &LoopExpansion, removed_paragraphs: &[usize]) -> LoopExpansion {
    LoopExpansion {
        tag_para_indices: shift_indices(&expansion.tag_para_indices, removed_paragraphs),
        body_para_indices: shift_indices(&expansion.body_para_indices, removed_paragraphs),
        iterations: expansion.iterations.clone(),
    }
}

/// Remap a row-loop expansion's row indices after row removals.
fn shift_row_loop_expansion(
    expansion: &TableRowLoopExpansion,
    removed_rows: &[usize],
) -> TableRowLoopExpansion {
    TableRowLoopExpansion {
        tag_row_indices: shift_indices(&expansion.tag_row_indices, removed_rows),
        body_row_indices: shift_indices(&expansion.body_row_indices, removed_rows),
        iterations: expansion.iterations.clone(),
        inline_tag_removals: expansion.inline_tag_removals.clone(),
    }
}

/// Shift text ranges by the text removed before them.
///
/// Used to move block-removal ranges from original coordinates into the
/// coordinates of the document that remains after element removals.
fn shift_ranges(ranges: &[(usize, usize)], removals: &[(usize, usize)]) -> Vec<(usize, usize)> {
    ranges
        .iter()
        .map(|&(start, end)| {
            let shift = removed_before(start, removals);
            (start.saturating_sub(shift), end.saturating_sub(shift))
        })
        .collect()
}

/// Total number of characters removed before `offset`.
fn removed_before(offset: usize, removals: &[(usize, usize)]) -> usize {
    removals
        .iter()
        .map(|&(start, end)| {
            if end <= offset {
                end - start
            } else {
                offset.saturating_sub(start)
            }
        })
        .sum()
}

/// Sort ranges and merge any that overlap or touch.
fn merge_ranges(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.retain(|(start, end)| end > start);
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// Adjust text replacement offsets to account for removed text.
///
/// `removals` must be sorted, merged, and expressed in the same coordinates as
/// the replacements.
fn adjust_replacement_offsets(
    replacements: &[&TextReplacement],
    removals: &[(usize, usize)],
) -> Vec<TextReplacement> {
    replacements
        .iter()
        .map(|repl| {
            let shift = removed_before(repl.start, removals);
            TextReplacement::new(
                repl.start.saturating_sub(shift),
                repl.end.saturating_sub(shift),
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
