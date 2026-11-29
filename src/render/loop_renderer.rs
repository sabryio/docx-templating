//! Loop expansion rendering.
//!
//! Applies `LoopExpansion` operations to document XML.  For each operation:
//!
//! 1. Extract the body paragraph XML template (the `<w:p>` elements between
//!    the tag lines).
//! 2. For each array element, render a copy of those paragraphs with the
//!    per-iteration context applied (variable substitution, nested conditionals).
//! 3. Concatenate all rendered copies and splice them before the first template
//!    paragraph in the document.
//! 4. Remove the original tag paragraphs and the body template paragraphs.
//!
//! Each body fragment is rendered directly against the extracted `<w:p>` bytes
//! using a scoped `EvalScope` that carries the loop item.  This avoids the
//! wrap/unwrap document-shell approach, which is fragile because quick-xml may
//! rewrite the wrapper XML in ways that break literal byte searches.

use crate::Result;
use crate::context::Context;
use crate::engine::LoopExpansion;
use crate::engine::evaluator::{EvalScope, evaluate_to_plan_with_scope};
use crate::options::TemplateOptions;
use crate::xml::text_plane::extract_text_plane;

use super::block::{extract_paragraphs_xml, insert_paragraphs, remove_paragraphs};
use super::inline::apply_text_replacements;

/// Apply all loop expansions in a render plan to the given XML bytes.
///
/// Expansions are applied sequentially in document order.  After each
/// expansion the paragraph indices in the document shift; a running
/// `index_offset` tracks the net change so subsequent expansions use correct
/// indices.
///
/// # Errors
///
/// Returns an error if XML is malformed or if per-iteration rendering fails.
pub(crate) fn apply_loop_expansions(
    xml: &[u8],
    expansions: &[&LoopExpansion],
    options: &TemplateOptions,
    part_name: &str,
) -> Result<Vec<u8>> {
    let mut result = xml.to_vec();
    let mut index_offset: isize = 0;

    for expansion in expansions {
        let before = count_paragraphs(&result);
        result = apply_one_expansion(&result, expansion, options, part_name, index_offset)?;
        let after = count_paragraphs(&result);

        // Measure the real change instead of assuming `iterations × body_len`:
        // a `SplitParagraph` replacement can add more paragraphs per iteration
        // than the template had, and the same-paragraph case overlaps indices.
        index_offset += after as isize - before as isize;
    }

    Ok(result)
}

fn apply_one_expansion(
    xml: &[u8],
    expansion: &LoopExpansion,
    options: &TemplateOptions,
    part_name: &str,
    index_offset: isize,
) -> Result<Vec<u8>> {
    // Adjust stored paragraph indices for shifts from prior expansions.
    let tag_indices: Vec<usize> = expansion
        .tag_para_indices
        .iter()
        .map(|&i| (i as isize + index_offset) as usize)
        .collect();

    let body_indices: Vec<usize> = expansion
        .body_para_indices
        .iter()
        .map(|&i| (i as isize + index_offset) as usize)
        .collect();

    if expansion.iterations.is_empty() {
        let mut all: Vec<usize> = tag_indices
            .iter()
            .chain(body_indices.iter())
            .copied()
            .collect();
        all.sort_unstable();
        all.dedup();
        return remove_paragraphs(xml, &all);
    }

    // ── Step 1: extract the body template XML fragment ───────────────────────
    // When there are no body paragraphs (empty body), the rendered copies are
    // themselves empty — nothing to insert, just remove the tag paragraphs.
    let body_template_xml = extract_paragraphs_xml(xml, &body_indices)?;

    // ── Step 2: render each iteration directly against the fragment ──────────
    let mut rendered_copies: Vec<u8> = Vec::new();

    // We need a `Context` to construct the outer scope — use an empty one.
    // All actual resolution is done through the `EvalScope` loop_item.
    let empty_ctx = Context::from_json(serde_json::Value::Object(serde_json::Map::new()));

    for iteration in &expansion.iterations {
        if body_template_xml.is_empty() {
            // No body paragraphs — nothing to render for this iteration.
            continue;
        }

        // Build a scoped eval context: the loop item is wired in so that
        // `{{item.field}}` and `{{.}}` resolve correctly without re-parsing
        // the document-level context.
        let scope = EvalScope::for_item(&empty_ctx, &iteration.item_name, &iteration.item_value);

        // Extract a fresh TextPlane from the raw body fragment bytes.
        // The body AST spans were normalised to fragment-relative offsets
        // (starting at 0) when the LoopExpansion was built.
        let fragment_plane = extract_text_plane(&body_template_xml)?;

        let iter_plan = evaluate_to_plan_with_scope(
            &iteration.body_ast,
            &scope,
            options,
            part_name,
            &fragment_plane,
        )?;

        // Apply only the text replacements from the iteration plan.
        // Block/paragraph removals inside loop bodies (nested conditionals)
        // are handled by the existing render pipeline when the body has
        // multi-paragraph structure.  For Phase 7 simple bodies, only
        // TextReplacement operations are emitted.
        let text_replacements = iter_plan.text_replacements();
        let block_removals = iter_plan.block_removals();
        let para_removals = iter_plan.paragraph_removals();
        let nested_loop_expansions = iter_plan.loop_expansions();

        let mut rendered = body_template_xml.clone();

        // Apply paragraph removals first (nested conditionals spanning paragraphs).
        if !para_removals.is_empty() {
            rendered = remove_paragraphs(&rendered, &para_removals)?;
        }

        // Apply block removals (inline conditional tags).
        if !block_removals.is_empty() {
            let working_plane = if para_removals.is_empty() {
                fragment_plane.clone()
            } else {
                extract_text_plane(&rendered)?
            };
            use super::block::remove_paragraph_blocks;
            rendered = remove_paragraph_blocks(&rendered, &block_removals, &working_plane)?;
        }

        // Apply nested paragraph-loop expansions (e.g. a {% for %} inside a loop body).
        // This must run after block/para removals so the paragraph indices in the
        // nested LoopExpansion (which are fragment-relative) still line up, and
        // before text replacements so the post-expansion plane is used for offsets.
        if !nested_loop_expansions.is_empty() {
            rendered =
                apply_loop_expansions(&rendered, &nested_loop_expansions, options, part_name)?;
        }

        // Apply text replacements (variable substitution).
        if !text_replacements.is_empty() {
            // Adjust replacement offsets for any removals that occurred.
            let updated_plane = extract_text_plane(&rendered)?;

            let all_removals: Vec<(usize, usize)> = {
                let para_text: Vec<(usize, usize)> = fragment_plane
                    .boundaries
                    .iter()
                    .filter(|b| para_removals.contains(&b.index))
                    .map(|b| (b.text_start, b.text_end))
                    .collect();
                let mut combined = para_text;
                combined.extend_from_slice(&block_removals);
                combined.sort_unstable_by_key(|r| r.0);
                combined
            };

            let adjusted_replacements = if !all_removals.is_empty() {
                adjust_replacement_offsets(&text_replacements, &all_removals)
            } else {
                text_replacements.iter().map(|r| (*r).clone()).collect()
            };

            let adjusted_refs: Vec<&crate::engine::TextReplacement> =
                adjusted_replacements.iter().collect();
            rendered = apply_text_replacements(
                &rendered,
                &adjusted_refs,
                &updated_plane,
                options.line_break_policy,
                options.preserve_whitespace,
                part_name,
            )?;
        }

        rendered_copies.extend_from_slice(&rendered);
    }

    // ── Step 3: insert rendered copies before the first template paragraph ───
    let first_template_para = tag_indices
        .iter()
        .chain(body_indices.iter())
        .copied()
        .min()
        .unwrap_or(0);

    let xml_after_insert = if rendered_copies.is_empty() {
        xml.to_vec()
    } else {
        insert_paragraphs(xml, first_template_para, &rendered_copies)?
    };

    // ── Step 4: remove tag + body template paragraphs ────────────────────────
    // Count the paragraphs actually inserted — SplitParagraph policy can
    // produce more paragraphs per iteration than body_indices.len(), so
    // we must count from the real rendered output rather than assuming a
    // fixed multiplier.
    let added = count_paragraphs(&rendered_copies);
    let mut remove_indices: Vec<usize> = tag_indices
        .iter()
        .chain(body_indices.iter())
        .map(|&i| i + added)
        .collect();
    remove_indices.sort_unstable();
    remove_indices.dedup();

    remove_paragraphs(&xml_after_insert, &remove_indices)
}

/// Count the number of `<w:p` opening tags in a rendered XML fragment.
///
/// Used to determine the actual number of paragraphs inserted by an iteration,
/// which may exceed `body_para_indices.len()` when `SplitParagraph` policy
/// produces additional paragraphs from a multi-line replacement value.
fn count_paragraphs(xml: &[u8]) -> usize {
    count_open_tags(xml, b"<w:p")
}

/// Count the number of `<w:tr` opening tags in a rendered XML fragment.
///
/// Mirrors [`count_paragraphs`] for table rows; used to keep the row
/// `index_offset` accurate across successive expansions.
fn count_rows(xml: &[u8]) -> usize {
    count_open_tags(xml, b"<w:tr")
}

/// Count occurrences of an element start-tag marker (`<w:p`, `<w:tr`, ...).
fn count_open_tags(xml: &[u8], marker: &[u8]) -> usize {
    let mut count = 0;
    let mut i = 0;
    while i + marker.len() <= xml.len() {
        if xml[i..].starts_with(marker) {
            // Make sure it's a tag boundary: next byte is '>', ' ', or '/'
            let next = xml.get(i + marker.len()).copied();
            if matches!(next, Some(b'>') | Some(b' ') | Some(b'/')) {
                count += 1;
            }
            i += marker.len();
        } else {
            i += 1;
        }
    }
    count
}

/// Adjust text replacement offsets to account for removed text ranges.
///
/// Mirrors the same logic in `part_renderer::render_part`.  Extracted here so
/// the loop renderer can apply it per-iteration on body fragments.
fn adjust_replacement_offsets(
    replacements: &[&crate::engine::TextReplacement],
    removals: &[(usize, usize)],
) -> Vec<crate::engine::TextReplacement> {
    use crate::engine::TextReplacement;

    replacements
        .iter()
        .map(|r| {
            let mut shift: usize = 0;
            for &(rem_start, rem_end) in removals {
                if rem_end <= r.start {
                    shift += rem_end - rem_start;
                } else if rem_start < r.start {
                    shift += r.start - rem_start;
                }
            }
            TextReplacement::new(r.start - shift, r.end - shift, r.replacement.clone())
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::engine::{LoopExpansion, LoopIteration};
    use crate::syntax::Span;
    use crate::syntax::ast::{Expression, Node, Path, PathSegment, VariableNode};
    use serde_json::json;

    fn make_var_node(path_str: &str, start: usize, end: usize) -> Node {
        let segments = path_str
            .split('.')
            .map(|s| PathSegment::Field(s.to_string()))
            .collect();
        Node::Variable(VariableNode {
            expression: Expression::Path(Path::new(segments)),
            span: Span::new("test", start, end),
        })
    }

    /// Three-paragraph document: {% for %} | body | {% endfor %}
    fn three_para_doc() -> Vec<u8> {
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:body></w:document>"#.to_vec()
    }

    // ── Core expansion ────────────────────────────────────────────────────────

    #[test]
    fn expand_object_array_two_elements() {
        let xml = three_para_doc();
        // Body fragment text is "{{item.name}}" — 13 chars, 0-relative in fragment.
        let body_ast = vec![make_var_node("item.name", 0, 13)];
        let expansion = LoopExpansion {
            tag_para_indices: vec![0, 2],
            body_para_indices: vec![1],
            iterations: vec![
                LoopIteration {
                    item_value: json!({"name": "Keyboard"}),
                    item_name: "item".to_string(),
                    body_ast: body_ast.clone(),
                },
                LoopIteration {
                    item_value: json!({"name": "Mouse"}),
                    item_name: "item".to_string(),
                    body_ast: body_ast.clone(),
                },
            ],
        };

        let opts = TemplateOptions::default();
        let result =
            apply_loop_expansions(&xml, &[&expansion], &opts, "word/document.xml").unwrap();
        let result_str = String::from_utf8_lossy(&result);

        assert!(result_str.contains("Keyboard"), "Should contain first item");
        assert!(result_str.contains("Mouse"), "Should contain second item");
        assert!(
            !result_str.contains("{% for"),
            "Tag paragraph should be gone"
        );
        assert!(
            !result_str.contains("{% endfor"),
            "Tag paragraph should be gone"
        );
        assert!(
            !result_str.contains("{{item.name}}"),
            "Placeholder should be replaced"
        );
        let pos_k = result_str.find("Keyboard").unwrap();
        let pos_m = result_str.find("Mouse").unwrap();
        assert!(pos_k < pos_m, "Items should appear in array order");
    }

    #[test]
    fn expand_primitive_array_with_current_item() {
        // Body uses PathSegment::Current ({{.}})
        let body_ast = vec![Node::Variable(VariableNode {
            expression: Expression::Path(Path::current()),
            span: Span::new("test", 0, 3),
        })];
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% for tag in tags %}</w:t></w:r></w:p><w:p><w:r><w:t>{{.}}</w:t></w:r></w:p><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:body></w:document>"#;
        let expansion = LoopExpansion {
            tag_para_indices: vec![0, 2],
            body_para_indices: vec![1],
            iterations: vec![
                LoopIteration {
                    item_value: json!("rust"),
                    item_name: "tag".to_string(),
                    body_ast: body_ast.clone(),
                },
                LoopIteration {
                    item_value: json!("docx"),
                    item_name: "tag".to_string(),
                    body_ast: body_ast.clone(),
                },
            ],
        };

        let opts = TemplateOptions::default();
        let result = apply_loop_expansions(xml, &[&expansion], &opts, "word/document.xml").unwrap();
        let result_str = String::from_utf8_lossy(&result);
        assert!(result_str.contains("rust"));
        assert!(result_str.contains("docx"));
        assert!(!result_str.contains("{%"));
    }

    #[test]
    fn empty_body_para_indices_removes_tag_only() {
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% for x in items %}{% endfor %}</w:t></w:r></w:p><w:p><w:r><w:t>After</w:t></w:r></w:p></w:body></w:document>"#;
        let expansion = LoopExpansion {
            tag_para_indices: vec![0],
            body_para_indices: vec![],
            iterations: vec![LoopIteration {
                item_value: json!("a"),
                item_name: "x".to_string(),
                body_ast: vec![],
            }],
        };
        let opts = TemplateOptions::default();
        let result = apply_loop_expansions(xml, &[&expansion], &opts, "word/document.xml").unwrap();
        let result_str = String::from_utf8_lossy(&result);
        assert!(result_str.contains("After"));
        assert!(!result_str.contains("{% for"));
    }

    // ── Diagnostic: fragment TextPlane ────────────────────────────────────────

    /// Verify that extract_paragraphs_xml followed by extract_text_plane
    /// captures the complete body text (all chars, correct length).
    /// This guards against the namespace-stripping bug where w:t is not
    /// recognised in a fragment without xmlns:w, producing a truncated plane.
    #[test]
    fn fragment_text_plane_for_extracted_body() {
        use crate::render::block::extract_paragraphs_xml;

        let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p><w:p><w:r><w:t>{{item.name}} x{{item.qty}}</w:t></w:r></w:p><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:body></w:document>"#;
        let body_xml = extract_paragraphs_xml(doc_xml, &[1]).unwrap();
        let plane = extract_text_plane(&body_xml).unwrap();

        assert_eq!(
            plane.text, "{{item.name}} x{{item.qty}}",
            "fragment TextPlane must capture full body text; got {:?}",
            plane.text
        );
        assert_eq!(plane.text.len(), 27);
        assert_eq!(plane.fragments.len(), 1);
        assert_eq!(plane.fragments[0].start, 0);
        assert_eq!(plane.fragments[0].end, 27);
    }

    /// Verify shift_ast_spans produces fragment-relative offsets that are
    /// within bounds for the extracted body fragment.
    #[test]
    fn shift_ast_spans_multi_variable_body() {
        use crate::engine::evaluator::shift_ast_spans;
        use crate::syntax::parse_template;
        use crate::xml::text_plane::extract_text_plane;

        let full_text = "{% for item in items %}{{item.name}} x{{item.qty}}{% endfor %}";
        let ast = parse_template(full_text).unwrap();
        let for_node = match &ast[0] {
            crate::syntax::ast::Node::For(f) => f,
            _ => panic!("expected ForNode"),
        };

        let body_start = for_node.body.first().map(|n| n.span().start).unwrap();
        let body_ast_relative = shift_ast_spans(&for_node.body, body_start);

        let body_xml = br#"<w:p><w:r><w:t>{{item.name}} x{{item.qty}}</w:t></w:r></w:p>"#;
        let fragment_plane = extract_text_plane(body_xml).unwrap();

        for node in &body_ast_relative {
            if let crate::syntax::ast::Node::Variable(v) = node {
                assert!(
                    v.span.end <= fragment_plane.text.len(),
                    "shifted span end {} must be <= fragment text length {}",
                    v.span.end,
                    fragment_plane.text.len()
                );
            }
        }
    }
}

// ── Table-row loop expansion ──────────────────────────────────────────────────

/// Apply all table-row loop expansions in a render plan to the given XML bytes.
///
/// Mirrors `apply_loop_expansions` at the `<w:tr>` level.  Expansions are
/// applied sequentially in document order with a running `index_offset` that
/// accounts for the net row count change after each expansion.
///
/// # Errors
///
/// Returns an error if XML is malformed or if per-iteration rendering fails.
pub(crate) fn apply_table_row_loop_expansions(
    xml: &[u8],
    expansions: &[&crate::engine::TableRowLoopExpansion],
    options: &TemplateOptions,
    part_name: &str,
) -> Result<Vec<u8>> {
    let mut result = xml.to_vec();
    let mut index_offset: isize = 0;

    for expansion in expansions {
        let before = count_rows(&result);
        result = apply_one_row_expansion(&result, expansion, options, part_name, index_offset)?;
        let after = count_rows(&result);

        // Measure the real change instead of assuming `iterations × body_rows`:
        // the same-row case has overlapping tag/body indices, and a rendered
        // copy may contain a different number of rows than the template.
        index_offset += after as isize - before as isize;
    }

    Ok(result)
}

fn apply_one_row_expansion(
    xml: &[u8],
    expansion: &crate::engine::TableRowLoopExpansion,
    options: &TemplateOptions,
    part_name: &str,
    index_offset: isize,
) -> Result<Vec<u8>> {
    use super::block::{extract_rows_xml, insert_rows, remove_rows};

    // Adjust stored row indices for shifts from prior expansions.
    let tag_indices: Vec<usize> = expansion
        .tag_row_indices
        .iter()
        .map(|&i| (i as isize + index_offset) as usize)
        .collect();

    let body_indices: Vec<usize> = expansion
        .body_row_indices
        .iter()
        .map(|&i| (i as isize + index_offset) as usize)
        .collect();

    if expansion.iterations.is_empty() {
        // Empty array — remove all tag + body rows.
        let mut all: Vec<usize> = tag_indices
            .iter()
            .chain(body_indices.iter())
            .copied()
            .collect();
        all.sort_unstable();
        all.dedup();
        return remove_rows(xml, &all);
    }

    // ── Step 1: extract the body template row XML fragment ────────────────────
    // Deduplicate body_indices because the same-row case produces tag and body
    // indices that overlap.
    let mut unique_body_indices = body_indices.clone();
    unique_body_indices.sort_unstable();
    unique_body_indices.dedup();

    let body_template_xml = extract_rows_xml(xml, &unique_body_indices)?;

    // ── Step 2: render each iteration against the fragment ────────────────────
    let mut rendered_copies: Vec<u8> = Vec::new();

    let empty_ctx = Context::from_json(serde_json::Value::Object(serde_json::Map::new()));

    for iteration in &expansion.iterations {
        if body_template_xml.is_empty() {
            continue;
        }

        let scope = EvalScope::for_item(&empty_ctx, &iteration.item_name, &iteration.item_value);
        let fragment_plane = extract_text_plane(&body_template_xml)?;

        let iter_plan = evaluate_to_plan_with_scope(
            &iteration.body_ast,
            &scope,
            options,
            part_name,
            &fragment_plane,
        )?;

        let text_replacements = iter_plan.text_replacements();
        let block_removals = iter_plan.block_removals();
        let para_removals = iter_plan.paragraph_removals();
        let nested_loop_expansions = iter_plan.loop_expansions();
        // Row removals inside a row body (nested table) are not supported in
        // Phase 8; they fall through to the paragraph/block path naturally.

        // Merge in the inline tag-text removals (same-row case).  These strip
        // the `{% for %}` and `{% endfor %}` text from every cloned row copy.
        // They are pre-computed by the evaluator as fragment-relative spans.
        let block_removals: Vec<(usize, usize)> = if !expansion.inline_tag_removals.is_empty() {
            let mut combined = block_removals;
            combined.extend_from_slice(&expansion.inline_tag_removals);
            combined.sort_unstable_by_key(|r| r.0);
            combined
        } else {
            block_removals
        };

        let mut rendered = body_template_xml.clone();

        if !para_removals.is_empty() {
            rendered = remove_paragraphs(&rendered, &para_removals)?;
        }

        if !block_removals.is_empty() {
            let working_plane = if para_removals.is_empty() {
                fragment_plane.clone()
            } else {
                extract_text_plane(&rendered)?
            };
            use super::block::remove_paragraph_blocks;
            rendered = remove_paragraph_blocks(&rendered, &block_removals, &working_plane)?;
        }

        // Apply nested paragraph-loop expansions (e.g. a {% for %} inside a row body cell).
        // Must run after block/para removals and before text replacements so the
        // post-expansion TextPlane is used for offset adjustment below.
        if !nested_loop_expansions.is_empty() {
            rendered =
                apply_loop_expansions(&rendered, &nested_loop_expansions, options, part_name)?;
        }

        if !text_replacements.is_empty() {
            let updated_plane = extract_text_plane(&rendered)?;

            let all_removals: Vec<(usize, usize)> = {
                let para_text: Vec<(usize, usize)> = fragment_plane
                    .boundaries
                    .iter()
                    .filter(|b| para_removals.contains(&b.index))
                    .map(|b| (b.text_start, b.text_end))
                    .collect();
                let mut combined = para_text;
                combined.extend_from_slice(&block_removals);
                combined.sort_unstable_by_key(|r| r.0);
                combined
            };

            let adjusted_replacements = if !all_removals.is_empty() {
                adjust_row_replacement_offsets(&text_replacements, &all_removals)
            } else {
                text_replacements.iter().map(|r| (*r).clone()).collect()
            };

            let adjusted_refs: Vec<&crate::engine::TextReplacement> =
                adjusted_replacements.iter().collect();
            rendered = apply_text_replacements(
                &rendered,
                &adjusted_refs,
                &updated_plane,
                options.line_break_policy,
                options.preserve_whitespace,
                part_name,
            )?;
        }

        rendered_copies.extend_from_slice(&rendered);
    }

    // ── Step 3: insert rendered copies before the first template row ──────────
    let first_template_row = tag_indices
        .iter()
        .chain(unique_body_indices.iter())
        .copied()
        .min()
        .unwrap_or(0);

    let xml_after_insert = if rendered_copies.is_empty() {
        xml.to_vec()
    } else {
        insert_rows(xml, first_template_row, &rendered_copies)?
    };

    // ── Step 4: remove tag + body template rows ───────────────────────────────
    let added = count_rows(&rendered_copies);
    let mut remove_indices: Vec<usize> = tag_indices
        .iter()
        .chain(unique_body_indices.iter())
        .map(|&i| i + added)
        .collect();
    remove_indices.sort_unstable();
    remove_indices.dedup();

    remove_rows(&xml_after_insert, &remove_indices)
}

/// Adjust text replacement offsets to account for removed text ranges inside a
/// row body fragment.
///
/// Separate from the paragraph-loop version in `loop_renderer` because the two
/// operate on different state; keeping them distinct avoids cross-contamination.
fn adjust_row_replacement_offsets(
    replacements: &[&crate::engine::TextReplacement],
    removals: &[(usize, usize)],
) -> Vec<crate::engine::TextReplacement> {
    use crate::engine::TextReplacement;

    replacements
        .iter()
        .map(|r| {
            let mut shift: usize = 0;
            for &(rem_start, rem_end) in removals {
                if rem_end <= r.start {
                    shift += rem_end - rem_start;
                } else if rem_start < r.start {
                    shift += r.start - rem_start;
                }
            }
            TextReplacement::new(r.start - shift, r.end - shift, r.replacement.clone())
        })
        .collect()
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod row_expansion_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::engine::{LoopIteration, TableRowLoopExpansion};
    use crate::syntax::Span;
    use crate::syntax::ast::{Expression, Node, Path, PathSegment, VariableNode};
    use serde_json::json;

    fn make_var(path_str: &str, start: usize, end: usize) -> Node {
        let segments = path_str
            .split('.')
            .map(|s| PathSegment::Field(s.to_string()))
            .collect();
        Node::Variable(VariableNode {
            expression: Expression::Path(Path::new(segments)),
            span: Span::new("test", start, end),
        })
    }

    /// Table with one template row: tag row (row 0) + body row (row 1) + endfor row (row 2).
    fn three_row_loop_table() -> Vec<u8> {
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#.to_vec()
    }

    #[test]
    fn expand_two_items_multi_row() {
        let xml = three_row_loop_table();
        // Body fragment text is "{{item.name}}" — 13 chars, 0-relative.
        let body_ast = vec![make_var("item.name", 0, 13)];
        let expansion = TableRowLoopExpansion {
            tag_row_indices: vec![0, 2],
            body_row_indices: vec![1],
            iterations: vec![
                LoopIteration {
                    item_value: json!({"name": "Keyboard"}),
                    item_name: "item".to_string(),
                    body_ast: body_ast.clone(),
                },
                LoopIteration {
                    item_value: json!({"name": "Mouse"}),
                    item_name: "item".to_string(),
                    body_ast: body_ast.clone(),
                },
            ],
            inline_tag_removals: vec![],
        };

        let opts = TemplateOptions::default();
        let result =
            apply_table_row_loop_expansions(&xml, &[&expansion], &opts, "word/document.xml")
                .unwrap();
        let s = String::from_utf8_lossy(&result);

        assert!(s.contains("Keyboard"), "first item should appear");
        assert!(s.contains("Mouse"), "second item should appear");
        assert!(!s.contains("{% for"), "tag row should be gone");
        assert!(!s.contains("{% endfor"), "endfor row should be gone");
        assert!(
            !s.contains("{{item.name}}"),
            "placeholder should be replaced"
        );
        assert!(
            s.find("Keyboard").unwrap() < s.find("Mouse").unwrap(),
            "items should be in array order"
        );
    }

    #[test]
    fn empty_array_removes_all_rows() {
        let xml = three_row_loop_table();
        let expansion = TableRowLoopExpansion {
            tag_row_indices: vec![0, 2],
            body_row_indices: vec![1],
            iterations: vec![],
            inline_tag_removals: vec![],
        };
        let opts = TemplateOptions::default();
        let result =
            apply_table_row_loop_expansions(&xml, &[&expansion], &opts, "word/document.xml")
                .unwrap();
        let s = String::from_utf8_lossy(&result);
        assert!(!s.contains("{% for"));
        assert!(!s.contains("{{item.name}}"));
        // Table wrapper should still be present (not corrupt).
        assert!(s.contains("<w:tbl>") || s.contains("w:tbl"));
    }

    #[test]
    fn same_row_case_produces_cloned_rows() {
        // When tag_row == body_row the renderer must still clone the row once
        // per iteration and remove the original.  The body_ast here is empty
        // (no substitutions) to avoid span-alignment complexity — the real
        // variable-substitution path for same-row is exercised end-to-end by
        // the integration test `table_loop_two_items`.
        let xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>template</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let expansion = TableRowLoopExpansion {
            tag_row_indices: vec![0],
            body_row_indices: vec![0],
            iterations: vec![
                LoopIteration {
                    item_value: json!({"name": "A"}),
                    item_name: "item".to_string(),
                    body_ast: vec![],
                },
                LoopIteration {
                    item_value: json!({"name": "B"}),
                    item_name: "item".to_string(),
                    body_ast: vec![],
                },
            ],
            inline_tag_removals: vec![],
        };
        let opts = TemplateOptions::default();
        let result =
            apply_table_row_loop_expansions(xml, &[&expansion], &opts, "word/document.xml")
                .unwrap();
        let s = String::from_utf8_lossy(&result);
        // The template row text appears twice (once per iteration) and the
        // original template row is removed, so exactly 2 copies exist.
        assert_eq!(
            s.matches("template").count(),
            2,
            "body row must be cloned once per iteration"
        );
    }
}
