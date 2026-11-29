//! Template AST evaluation.
//!
//! Evaluates parsed template AST against context data to produce render plans.

use crate::context::Context;
use crate::engine::plan::{LoopIteration, RenderPlan, TextReplacement};
use crate::engine::{
    conversion::value_to_string, path::resolve_path, truthiness::is_truthy, RenderError,
};
use crate::options::{MissingValuePolicy, TemplateOptions};
use crate::syntax::ast::{Expression, Node, Path, PathSegment};
use crate::xml::text_plane::TextPlane;
use serde_json::Value;

// ---------------------------------------------------------------------------
// Scope
// ---------------------------------------------------------------------------

/// Evaluation scope that threads the outer context with an optional loop item.
///
/// Keeping scope separate from `Context` avoids leaking engine state into the
/// public API. `Context` stays immutable; `EvalScope` is an ephemeral stack
/// frame used only during evaluation.
///
/// # SRP
/// Owns scope resolution only — no rendering, no XML knowledge.
pub(crate) struct EvalScope<'a> {
    context: &'a Context,
    /// Present inside a `{% for %}` body; absent at the top level.
    loop_item: Option<(&'a str, &'a Value)>,
}

impl<'a> EvalScope<'a> {
    /// Top-level scope — no loop item in context.
    pub(crate) fn new(context: &'a Context) -> Self {
        Self {
            context,
            loop_item: None,
        }
    }

    /// Create a child scope for one loop iteration.
    pub(crate) fn for_item(
        context: &'a Context,
        item_name: &'a str,
        item_value: &'a Value,
    ) -> Self {
        Self {
            context,
            loop_item: Some((item_name, item_value)),
        }
    }

    /// Resolve a path, checking the loop item name before the outer context.
    fn resolve_path(&self, path: &Path) -> crate::Result<Option<&Value>> {
        // Current item (`.`) always resolves to the innermost loop value.
        if path.segments == [PathSegment::Current] {
            return match self.loop_item {
                Some((_, val)) => Ok(Some(val)),
                None => Err(RenderError::CurrentItemOutsideLoop.into()),
            };
        }

        // If the first segment matches the loop variable name, resolve the
        // remainder against the item value rather than the outer context.
        if let (Some((name, val)), Some(PathSegment::Field(first))) =
            (self.loop_item, path.segments.first())
        {
            if first == name {
                let tail = Path::new(path.segments[1..].to_vec());
                if tail.segments.is_empty() {
                    return Ok(Some(val));
                }
                return resolve_path(val, &tail);
            }
        }

        resolve_path(self.context.root(), path)
    }
}

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

/// Evaluate an AST to produce a render plan.
///
/// Walks the AST nodes and resolves variable placeholders against the context,
/// building a plan of text replacements, block/paragraph removals, and loop
/// expansions.
///
/// # Errors
///
/// Returns error if:
/// - A variable path cannot be resolved and policy is Error
/// - A value cannot be converted to string
/// - `{% for %}` iterates over a non-array value
pub fn evaluate_to_plan(
    ast: &[Node],
    context: &Context,
    options: &TemplateOptions,
    part_name: &str,
    text_plane: &TextPlane,
) -> crate::Result<RenderPlan> {
    let scope = EvalScope::new(context);
    evaluate_to_plan_with_scope(ast, &scope, options, part_name, text_plane)
}

/// Internal variant that accepts an already-constructed `EvalScope`.
///
/// Used by the loop renderer to pass a scope that carries the current loop
/// item, enabling `{{item.field}}` and `{{.}}` resolution inside loop bodies
/// without re-wrapping the context into a new `Context` object.
pub(crate) fn evaluate_to_plan_with_scope(
    ast: &[Node],
    scope: &EvalScope<'_>,
    options: &TemplateOptions,
    part_name: &str,
    text_plane: &TextPlane,
) -> crate::Result<RenderPlan> {
    let mut plan = RenderPlan::new(part_name.to_string());

    for node in ast {
        evaluate_node(node, scope, options, text_plane, &mut plan)?;
    }

    Ok(plan)
}

// ---------------------------------------------------------------------------
// Node dispatch
// ---------------------------------------------------------------------------

/// Evaluate a single node — shared by the top-level loop and recursive calls.
fn evaluate_node(
    node: &Node,
    scope: &EvalScope<'_>,
    options: &TemplateOptions,
    text_plane: &TextPlane,
    plan: &mut RenderPlan,
) -> crate::Result<()> {
    match node {
        Node::Text(_) | Node::Comment(_) => Ok(()),
        Node::Variable(var_node) => {
            let replacement =
                evaluate_variable(&var_node.expression, scope, options, &plan.part_name)?;
            plan.add_replacement(TextReplacement::new(
                var_node.span.start,
                var_node.span.end,
                replacement,
            ));
            Ok(())
        }
        Node::If(if_node) => evaluate_if_node(if_node, scope, options, text_plane, plan),
        Node::For(for_node) => evaluate_for_node(for_node, scope, options, text_plane, plan),
    }
}

// ---------------------------------------------------------------------------
// Variable evaluation
// ---------------------------------------------------------------------------

fn evaluate_variable(
    expression: &Expression,
    scope: &EvalScope<'_>,
    options: &TemplateOptions,
    plan_part_name: &str,
) -> crate::Result<String> {
    let path = extract_path(expression)?;
    let value = scope.resolve_path(path)?;

    match value {
        Some(v) => value_to_string(v),
        None => match options.missing_value_policy {
            MissingValuePolicy::Error => Err(RenderError::MissingValue {
                path: format_path(path),
                part: Some(plan_part_name.to_owned()),
            }
            .into()),
            MissingValuePolicy::Empty => Ok(String::new()),
            MissingValuePolicy::KeepPlaceholder => Ok(format!("{{{{{}}}}}", format_path(path))),
        },
    }
}

// ---------------------------------------------------------------------------
// If evaluation
// ---------------------------------------------------------------------------

fn evaluate_if_node(
    if_node: &crate::syntax::ast::IfNode,
    scope: &EvalScope<'_>,
    options: &TemplateOptions,
    text_plane: &TextPlane,
    plan: &mut RenderPlan,
) -> crate::Result<()> {
    let condition_value = evaluate_condition(&if_node.condition, scope)?;
    let is_condition_true = is_truthy(&condition_value);

    if is_condition_true {
        for node in &if_node.then_branch {
            evaluate_node(node, scope, options, text_plane, plan)?;
        }
        if let (Some(first), Some(last)) = (if_node.then_branch.first(), if_node.then_branch.last())
        {
            emit_removal(if_node.span.start, first.span().start, text_plane, plan);
            emit_removal(last.span().end, if_node.span.end, text_plane, plan);
        }
    } else if let Some(else_branch) = &if_node.else_branch {
        for node in else_branch {
            evaluate_node(node, scope, options, text_plane, plan)?;
        }
        if let (Some(first), Some(last)) = (else_branch.first(), else_branch.last()) {
            emit_removal(if_node.span.start, first.span().start, text_plane, plan);
            emit_removal(last.span().end, if_node.span.end, text_plane, plan);
        }
    } else {
        emit_removal(if_node.span.start, if_node.span.end, text_plane, plan);
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// For evaluation
// ---------------------------------------------------------------------------

fn evaluate_for_node(
    for_node: &crate::syntax::ast::ForNode,
    scope: &EvalScope<'_>,
    options: &TemplateOptions,
    text_plane: &TextPlane,
    plan: &mut RenderPlan,
) -> crate::Result<()> {
    let iterable_path = extract_path(&for_node.iterable)?;
    let iterable_value = scope.resolve_path(iterable_path)?;

    let array = match iterable_value {
        None | Some(Value::Null) => {
            // Treat missing/null as empty — remove all loop paragraphs cleanly.
            emit_loop_removal_all(for_node, text_plane, plan);
            return Ok(());
        }
        Some(Value::Array(arr)) => arr,
        Some(other) => {
            return Err(RenderError::ExpectedIterable {
                path: format_path(iterable_path),
                actual: type_name(other).to_string(),
                part: Some(plan.part_name.clone()),
            }
            .into());
        }
    };

    if array.is_empty() {
        emit_loop_removal_all(for_node, text_plane, plan);
        return Ok(());
    }

    let body_start = for_node
        .body
        .first()
        .map(|n| n.span().start)
        .unwrap_or(for_node.span.end);
    let body_end = for_node
        .body
        .last()
        .map(|n| n.span().end)
        .unwrap_or(for_node.span.start);

    // Table-row context takes priority over paragraph context.  Detect this
    // before shifting AST spans because the same-row case needs a different
    // delta: the fragment is the full row text (starting at for_node.span.start
    // in document coordinates), so all AST spans must be shifted by
    // for_node.span.start rather than body_start.
    let (tag_row_indices, body_row_indices) = resolve_loop_row_indices(for_node, text_plane);
    // A row loop is only well-defined when the tags themselves sit in their own
    // rows.  Body rows alone are not enough: when the tags are ordinary
    // paragraphs that happen to wrap a table, the body "rows" are the table's
    // rows and cloning them would be meaningless.
    let is_row_loop = !tag_row_indices.is_empty();

    // A row loop whose body is not made of rows would drop the body entirely.
    if is_row_loop && body_row_indices.is_empty() && body_start < body_end {
        return Err(RenderError::UnsupportedBlockPlacement {
            message: "for-block tags are inside table rows but its body is not; \
                      {% for %} and {% endfor %} must enclose whole table rows"
                .to_string(),
            part: Some(plan.part_name.clone()),
        }
        .into());
    }

    // For the same-row case the body fragment IS the full row, so the correct
    // shift delta is the row's text start (== for_node.span.start).  For
    // multi-row and paragraph cases the delta is body_start as before.
    let is_same_row =
        is_row_loop && tag_row_indices.len() == 1 && body_row_indices == tag_row_indices;

    // Every tag must live in a container that can be deleted whole. The
    // same-row case is exempt: there the row is cloned once per iteration and
    // the tag text is erased inline (`inline_tag_removals`). In every other
    // case a tag that shares its paragraph/row with other text cannot be
    // removed without either deleting that text or leaving the tag behind, so
    // the template is rejected instead of silently emitting `{% for %}`.
    if !is_same_row {
        ensure_tags_removable(
            for_node,
            text_plane,
            body_start,
            body_end,
            is_row_loop,
            plan,
        )?;
    }

    let shift_delta = if is_same_row {
        for_node.span.start
    } else {
        body_start
    };

    // Shift body AST spans to be fragment-relative (0-based against the
    // extracted body fragment's TextPlane).
    //
    // Same-row: the body fragment IS the full row text (from for_node.span.start
    // to for_node.span.end).  Shift by for_node.span.start so every span
    // inside the for-block becomes 0-relative against that full-row fragment.
    // Multi-row / paragraph: shift only body nodes by body_start as before.
    let body_ast_relative = shift_ast_spans(&for_node.body, shift_delta);

    // Eagerly validate nested nodes against the first item's scope so type
    // errors surface at evaluate-time rather than render-time.
    //
    // The nodes passed to `evaluate_node` keep their original, document-relative
    // spans: the `text_plane` below is the document plane, and the shifted
    // `body_ast_relative` spans are fragment-relative, so using them here would
    // resolve spans against the wrong text (and, for nested blocks, compute
    // nonsense ranges). Only the shape of the evaluation matters — the plan it
    // builds is thrown away.
    if let Some(first_item) = array.first() {
        let child_scope = EvalScope::for_item(scope.context, &for_node.item_name, first_item);
        let mut _validation_plan = RenderPlan::new(plan.part_name.clone());
        for node in &for_node.body {
            evaluate_node(
                node,
                &child_scope,
                options,
                text_plane,
                &mut _validation_plan,
            )?;
        }
    }

    let iterations: Vec<LoopIteration> = array
        .iter()
        .map(|item_value| LoopIteration {
            item_value: item_value.clone(),
            item_name: for_node.item_name.clone(),
            body_ast: body_ast_relative.clone(),
        })
        .collect();

    if is_row_loop {
        // For the same-row case: compute fragment-relative spans for the
        // opening and closing tag text so the renderer can strip them from
        // every cloned copy.
        let inline_tag_removals = if is_same_row {
            let body_start_doc = for_node
                .body
                .first()
                .map(|n| n.span().start)
                .unwrap_or(for_node.span.end);
            let body_end_doc = for_node
                .body
                .last()
                .map(|n| n.span().end)
                .unwrap_or(for_node.span.start);
            let delta = for_node.span.start;
            // Opening tag: [for_node.span.start, body_start_doc) → fragment [0, body_start_doc - delta)
            // Closing tag: [body_end_doc, for_node.span.end)    → fragment [body_end_doc - delta, for_node.span.end - delta)
            let open_end = body_start_doc.saturating_sub(delta);
            let close_start = body_end_doc.saturating_sub(delta);
            let close_end = for_node.span.end.saturating_sub(delta);
            let mut removals = Vec::new();
            if open_end > 0 {
                removals.push((0, open_end));
            }
            if close_start < close_end {
                removals.push((close_start, close_end));
            }
            removals
        } else {
            Vec::new()
        };
        plan.add_table_row_loop_expansion(
            tag_row_indices,
            body_row_indices,
            iterations,
            inline_tag_removals,
        );
        return Ok(());
    }

    // Paragraph-level loop: identify tag paragraphs ({% for %} and
    // {% endfor %} lines) and body paragraphs (the template content between
    // them).
    //
    // Guard: if the body covers complete `<w:tr>` elements the body paragraphs
    // live inside table cells.  Cloning them would pull them out of the table
    // and silently destroy its structure, so reject the template instead.
    if !text_plane.rows_in_range(body_start, body_end).is_empty() {
        return Err(RenderError::UnsupportedBlockPlacement {
            message: "for-block body contains complete table rows, but the \
                      {% for %} and {% endfor %} tags are not in rows of their own; \
                      place each tag in a separate table row to loop over rows"
                .to_string(),
            part: Some(plan.part_name.clone()),
        }
        .into());
    }

    let (tag_para_indices, body_para_indices) = resolve_loop_para_indices(for_node, text_plane);
    plan.add_loop_expansion(tag_para_indices, body_para_indices, iterations);
    Ok(())
}

/// Remove every paragraph covered by the for block when the array is empty or missing.
fn emit_loop_removal_all(
    for_node: &crate::syntax::ast::ForNode,
    text_plane: &TextPlane,
    plan: &mut RenderPlan,
) {
    emit_removal(for_node.span.start, for_node.span.end, text_plane, plan);
}

/// Determine which paragraph indices are tag lines vs. body lines for a for block.
///
/// The opening `{% for %}` tag and closing `{% endfor %}` tag each occupy their
/// own `<w:p>` element (the standard Word layout).  Body paragraphs are those
/// between them.
///
/// Returns `(tag_indices, body_indices)`.  If the block is single-paragraph
/// (tag and body in the same `<w:p>`) both sets may overlap — the caller
/// handles that via `emit_removal` in `emit_loop_removal_all`.
fn resolve_loop_para_indices(
    for_node: &crate::syntax::ast::ForNode,
    text_plane: &TextPlane,
) -> (Vec<usize>, Vec<usize>) {
    let body_start = for_node
        .body
        .first()
        .map(|n| n.span().start)
        .unwrap_or(for_node.span.end);
    let body_end = for_node
        .body
        .last()
        .map(|n| n.span().end)
        .unwrap_or(for_node.span.start);

    // Tag paragraphs: fully covered by the opening or closing tag text ranges.
    let open_tag_paras = text_plane.paragraphs_in_range(for_node.span.start, body_start);
    let close_tag_paras = text_plane.paragraphs_in_range(body_end, for_node.span.end);

    let mut tag_para_indices: Vec<usize> = open_tag_paras
        .iter()
        .chain(close_tag_paras.iter())
        .copied()
        .collect();
    tag_para_indices.sort_unstable();
    tag_para_indices.dedup();

    // Body paragraphs: fully covered by [body_start, body_end).
    let body_para_indices = if body_start < body_end {
        text_plane.paragraphs_in_range(body_start, body_end)
    } else {
        Vec::new()
    };

    (tag_para_indices, body_para_indices)
}

/// Determine which row indices are tag rows vs. body rows for a for block.
///
/// Returns `(tag_row_indices, body_row_indices)`.  Both vecs are empty when
/// the for block does not align with any `<w:tr>` boundaries (i.e. it is a
/// paragraph-level loop), which is the signal to fall through to
/// `resolve_loop_para_indices`.
///
/// Two structural cases are handled:
///
/// **Same-row**: the entire for-block (tag + body + endfor) lives inside a
/// single `<w:tr>`.  Detected when `rows_in_range(span.start, span.end)`
/// returns exactly one row.  Both `tag_row_indices` and `body_row_indices`
/// contain that single row index; the row renderer clones the whole row and
/// strips the tag text via inline `BlockRemoval` ops from the iteration plan.
///
/// **Multi-row range**: `{% for %}` is in its own `<w:tr>` (tag row), body
/// occupies one or more intermediate rows, and `{% endfor %}` is in its own
/// `<w:tr>` (tag row).  Detected when separate rows align with the tag spans
/// and the body span.
fn resolve_loop_row_indices(
    for_node: &crate::syntax::ast::ForNode,
    text_plane: &TextPlane,
) -> (Vec<usize>, Vec<usize>) {
    let body_start = for_node
        .body
        .first()
        .map(|n| n.span().start)
        .unwrap_or(for_node.span.end);
    let body_end = for_node
        .body
        .last()
        .map(|n| n.span().end)
        .unwrap_or(for_node.span.start);

    // ── Same-row detection ────────────────────────────────────────────────────
    // If the entire for-block span fits inside one row, that row is both the
    // tag container and the body template.  We check this first because
    // rows_in_range on the tag-only sub-spans would return nothing (the row
    // text extends beyond those spans).
    //
    // The row must also *contain* the whole block: a row can be fully covered
    // by the block span (e.g. a table wrapped by body-level tag paragraphs)
    // without containing the tags, which is not a same-row loop.
    let whole_block_rows = text_plane.rows_in_range(for_node.span.start, for_node.span.end);
    if whole_block_rows.len() == 1 {
        let row = whole_block_rows[0];
        let contains_block = text_plane.boundaries_row.get(row).is_some_and(|boundary| {
            boundary.text_start <= for_node.span.start && for_node.span.end <= boundary.text_end
        });
        if contains_block {
            return (vec![row], vec![row]);
        }
    }

    // ── Multi-row range detection ─────────────────────────────────────────────
    // Tag rows: rows whose text is fully covered by the opening or closing tag
    // span (i.e. the row contains only the tag, nothing else).
    let open_tag_rows = text_plane.rows_in_range(for_node.span.start, body_start);
    let close_tag_rows = text_plane.rows_in_range(body_end, for_node.span.end);

    // Body rows: rows fully covered by [body_start, body_end).
    let body_row_indices = if body_start < body_end {
        text_plane.rows_in_range(body_start, body_end)
    } else {
        Vec::new()
    };

    // If no tag rows are identified this is not a row-level loop.
    if open_tag_rows.is_empty() && close_tag_rows.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let mut tag_row_indices: Vec<usize> = open_tag_rows
        .iter()
        .chain(close_tag_rows.iter())
        .copied()
        .collect();
    tag_row_indices.sort_unstable();
    tag_row_indices.dedup();

    (tag_row_indices, body_row_indices)
}

/// Reject a for-block whose tags cannot be removed without touching other text.
///
/// The renderer deletes tag containers (paragraphs, or table rows) whole. A tag
/// that shares its container with other text cannot be handled that way: the
/// container either has to be removed (deleting unrelated text) or kept
/// (leaving `{% for %}` in the output). Loop tags have no inline-erasure path,
/// so the template is rejected with an actionable message rather than rendered
/// with template syntax still in it.
///
/// A container is *removable* when it lies entirely in the tag-only region of
/// the block — inside the block but outside the body. The check passes when
/// every character of both tag spans is covered by removable containers.
fn ensure_tags_removable(
    for_node: &crate::syntax::ast::ForNode,
    text_plane: &TextPlane,
    body_start: usize,
    body_end: usize,
    use_rows: bool,
    plan: &RenderPlan,
) -> crate::Result<()> {
    let block_start = for_node.span.start;
    let block_end = for_node.span.end;

    let units: Vec<(usize, usize)> = if use_rows {
        text_plane
            .boundaries_row
            .iter()
            .map(|b| (b.text_start, b.text_end))
            .collect()
    } else {
        text_plane
            .boundaries
            .iter()
            .map(|b| (b.text_start, b.text_end))
            .collect()
    };

    let removable: Vec<(usize, usize)> = units
        .into_iter()
        .filter(|&(start, end)| {
            // Inside the opening-tag region, or inside the closing-tag region.
            (start >= block_start && end <= body_start) || (start >= body_end && end <= block_end)
        })
        .collect();

    let covered = |tag_start: usize, tag_end: usize| -> bool {
        if tag_start >= tag_end {
            return true;
        }
        let mut cursor = tag_start;
        for &(start, end) in &removable {
            let start = start.max(tag_start);
            let end = end.min(tag_end);
            if end <= cursor {
                continue;
            }
            if start > cursor {
                return false;
            }
            cursor = end;
            if cursor >= tag_end {
                return true;
            }
        }
        cursor >= tag_end
    };

    if covered(block_start, body_start) && covered(body_end, block_end) {
        return Ok(());
    }

    Err(RenderError::UnsupportedBlockPlacement {
        message: "a {% for %} or {% endfor %} tag shares its paragraph (or table row) \
                  with other text, so it cannot be removed without deleting that text; \
                  put each tag in a paragraph of its own, or in its own table row when \
                  looping over rows"
            .to_string(),
        part: Some(plan.part_name.clone()),
    }
    .into())
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// Emit the appropriate removal operation(s) for the range `[start, end)`.
///
/// Priority order:
/// 1. If the range aligns with complete `<w:tr>` elements → `RowRemoval`.
/// 2. If the range aligns with complete `<w:p>` elements → `ParagraphRemoval`,
///    plus `BlockRemoval` for any fringe text outside those paragraphs.
/// 3. Otherwise → `BlockRemoval` (inline text erasure within a paragraph).
fn emit_removal(start: usize, end: usize, text_plane: &TextPlane, plan: &mut RenderPlan) {
    if start >= end {
        return;
    }

    // Row-level check: if the range is fully covered by table rows, remove
    // those rows as whole elements.  Fringe handling mirrors the paragraph
    // case below.
    let row_indices = text_plane.rows_in_range(start, end);
    if !row_indices.is_empty() {
        plan.add_row_removal(row_indices.clone());

        let covered_start = text_plane
            .boundaries_row
            .iter()
            .filter(|r| row_indices.contains(&r.index))
            .map(|r| r.text_start)
            .min()
            .unwrap_or(start);

        let covered_end = text_plane
            .boundaries_row
            .iter()
            .filter(|r| row_indices.contains(&r.index))
            .map(|r| r.text_end)
            .max()
            .unwrap_or(end);

        if start < covered_start {
            plan.add_block_removal(start, covered_start);
        }
        if covered_end < end {
            plan.add_block_removal(covered_end, end);
        }
        return;
    }

    // Paragraph-level check.
    let para_indices = text_plane.paragraphs_in_range(start, end);

    if para_indices.is_empty() {
        plan.add_block_removal(start, end);
        return;
    }

    plan.add_paragraph_removal(para_indices.clone());

    let covered_start = text_plane
        .boundaries
        .iter()
        .filter(|b| para_indices.contains(&b.index))
        .map(|b| b.text_start)
        .min()
        .unwrap_or(start);

    let covered_end = text_plane
        .boundaries
        .iter()
        .filter(|b| para_indices.contains(&b.index))
        .map(|b| b.text_end)
        .max()
        .unwrap_or(end);

    if start < covered_start {
        plan.add_block_removal(start, covered_start);
    }
    if covered_end < end {
        plan.add_block_removal(covered_end, end);
    }
}

fn evaluate_condition(expression: &Expression, scope: &EvalScope<'_>) -> crate::Result<Value> {
    match expression {
        Expression::Path(path) => {
            let value = scope.resolve_path(path)?;
            Ok(value.cloned().unwrap_or(Value::Null))
        }
        Expression::Not(inner_expr) => {
            let inner_value = evaluate_condition(inner_expr, scope)?;
            Ok(Value::Bool(!is_truthy(&inner_value)))
        }
    }
}

fn extract_path(expression: &Expression) -> crate::Result<&Path> {
    match expression {
        Expression::Path(path) => Ok(path),
        Expression::Not(_) => Err(RenderError::UnsupportedBlockPlacement {
            message: "'not' expressions not supported in variable context".to_string(),
            part: None,
        }
        .into()),
    }
}

fn format_path(path: &Path) -> String {
    if path.segments.is_empty() {
        return String::from(".");
    }
    path.segments
        .iter()
        .map(|seg| match seg {
            PathSegment::Field(name) => name.clone(),
            PathSegment::Index(idx) => idx.to_string(),
            PathSegment::Current => String::from("."),
        })
        .collect::<Vec<_>>()
        .join(".")
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Shift all span offsets in an AST by `delta`, returning a new AST.
///
/// Body AST nodes are parsed with document-relative offsets. When the loop
/// body is extracted as a standalone XML fragment, its TextPlane starts at
/// offset 0. Subtracting `body_start` from every span makes the body AST
/// usable against the fragment's TextPlane.
pub(crate) fn shift_ast_spans(nodes: &[Node], delta: usize) -> Vec<Node> {
    nodes.iter().map(|n| shift_node(n, delta)).collect()
}

fn shift_node(node: &Node, delta: usize) -> Node {
    use crate::syntax::ast::{CommentNode, ForNode, IfNode, TextNode, VariableNode};
    use crate::syntax::Span;

    fn shift(span: &Span, delta: usize) -> Span {
        Span::new(
            span.part.clone(),
            span.start.saturating_sub(delta),
            span.end.saturating_sub(delta),
        )
    }

    match node {
        Node::Text(n) => Node::Text(TextNode {
            text: n.text.clone(),
            span: shift(&n.span, delta),
        }),
        Node::Variable(n) => Node::Variable(VariableNode {
            expression: n.expression.clone(),
            span: shift(&n.span, delta),
        }),
        Node::If(n) => Node::If(IfNode {
            condition: n.condition.clone(),
            then_branch: shift_ast_spans(&n.then_branch, delta),
            else_branch: n.else_branch.as_ref().map(|b| shift_ast_spans(b, delta)),
            span: shift(&n.span, delta),
        }),
        Node::For(n) => Node::For(ForNode {
            item_name: n.item_name.clone(),
            iterable: n.iterable.clone(),
            body: shift_ast_spans(&n.body, delta),
            span: shift(&n.span, delta),
        }),
        Node::Comment(n) => Node::Comment(CommentNode {
            text: n.text.clone(),
            span: shift(&n.span, delta),
        }),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::syntax::ast::PathSegment;
    use crate::syntax::Span;
    use crate::xml::text_plane::TextPlane;
    use serde_json::json;

    fn make_var_node(path_str: &str, start: usize, end: usize) -> Node {
        let segments = path_str
            .split('.')
            .map(|s| PathSegment::Field(s.to_string()))
            .collect();
        Node::Variable(crate::syntax::ast::VariableNode {
            expression: Expression::Path(Path::new(segments)),
            span: Span::new("test", start, end),
        })
    }

    /// Empty text plane — all removals fall through to `BlockRemoval`.
    fn empty_plane() -> TextPlane {
        TextPlane::new()
    }

    /// Build a text plane from one paragraph of text per entry.
    ///
    /// Lets evaluator tests use realistic paragraph boundaries so placement
    /// rules (which need to know where each paragraph starts and ends) can be
    /// exercised without hand-assembling a `TextPlane`.
    fn plane_from_paragraphs(paragraphs: &[&str]) -> TextPlane {
        let body: String = paragraphs
            .iter()
            .map(|text| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"))
            .collect();
        let xml = format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
        );
        crate::xml::text_plane::extract_text_plane(xml.as_bytes()).unwrap()
    }

    // ── Variable tests ───────────────────────────────────────────────────────

    #[test]
    fn evaluate_simple_variable() {
        let ast = vec![make_var_node("name", 0, 8)];
        let ctx = Context::from_json(json!({"name": "Ada"}));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements.len(), 1);
        assert_eq!(replacements[0].start, 0);
        assert_eq!(replacements[0].end, 8);
        assert_eq!(replacements[0].replacement, "Ada");
    }

    #[test]
    fn evaluate_nested_path() {
        let ast = vec![Node::Variable(crate::syntax::ast::VariableNode {
            expression: Expression::Path(Path::new(vec![
                PathSegment::Field("user".to_string()),
                PathSegment::Field("name".to_string()),
            ])),
            span: Span::new("test", 0, 13),
        })];
        let ctx = Context::from_json(json!({"user": {"name": "Grace"}}));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements[0].replacement, "Grace");
    }

    #[test]
    fn missing_value_with_error_policy() {
        let ast = vec![make_var_node("missing", 0, 11)];
        let ctx = Context::from_json(json!({}));
        let opts = TemplateOptions::default();

        let result = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane());
        assert!(result.is_err());
    }

    #[test]
    fn missing_value_with_empty_policy() {
        let ast = vec![make_var_node("missing", 0, 11)];
        let ctx = Context::from_json(json!({}));
        let opts = TemplateOptions::default().missing_value_policy(MissingValuePolicy::Empty);

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements[0].replacement, "");
    }

    #[test]
    fn missing_value_with_keep_placeholder_policy() {
        let ast = vec![make_var_node("missing", 0, 11)];
        let ctx = Context::from_json(json!({}));
        let opts =
            TemplateOptions::default().missing_value_policy(MissingValuePolicy::KeepPlaceholder);

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements[0].replacement, "{{missing}}");
    }

    #[test]
    fn missing_value_error_contains_part_name() {
        let ast = vec![make_var_node("missing", 0, 11)];
        let ctx = Context::from_json(json!({}));
        let opts = TemplateOptions::default();

        let err =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("word/document.xml"),
            "error message should contain part name, got: {msg}"
        );
        assert!(
            msg.contains("missing"),
            "error message should contain the path, got: {msg}"
        );
    }

    #[test]
    fn expected_iterable_error_contains_part_name() {
        use crate::syntax::ast::ForNode;
        use crate::syntax::Span;
        let for_node = Node::For(ForNode {
            item_name: "item".to_string(),
            iterable: Expression::Path(Path::field("notanarray")),
            body: vec![],
            span: Span::new("test", 0, 40),
        });
        let ast = vec![for_node];
        let ctx = Context::from_json(json!({ "notanarray": {"key": "value"} }));
        let opts = TemplateOptions::default();

        let err =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("word/document.xml"),
            "error message should contain part name, got: {msg}"
        );
        assert!(
            msg.contains("notanarray"),
            "error message should contain the path, got: {msg}"
        );
    }

    #[test]
    fn text_nodes_ignored() {
        let ast = vec![Node::Text(crate::syntax::ast::TextNode {
            text: "Hello".to_string(),
            span: Span::new("test", 0, 5),
        })];
        let ctx = Context::from_json(json!({}));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        assert_eq!(plan.text_replacements().len(), 0);
    }

    // ── If tests ─────────────────────────────────────────────────────────────

    #[test]
    fn if_block_with_truthy_condition() {
        let ast = vec![Node::If(crate::syntax::ast::IfNode {
            condition: Expression::Path(Path::field("active")),
            then_branch: vec![make_var_node("name", 20, 28)],
            else_branch: None,
            span: Span::new("test", 0, 40),
        })];
        let ctx = Context::from_json(json!({"active": true, "name": "Ada"}));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements.len(), 1);
        assert_eq!(replacements[0].replacement, "Ada");
    }

    #[test]
    fn if_block_with_falsy_condition_no_else() {
        let ast = vec![Node::If(crate::syntax::ast::IfNode {
            condition: Expression::Path(Path::field("active")),
            then_branch: vec![make_var_node("name", 20, 28)],
            else_branch: None,
            span: Span::new("test", 0, 40),
        })];
        let ctx = Context::from_json(json!({"active": false, "name": "Ada"}));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        let removals = plan.block_removals();
        assert_eq!(removals.len(), 1);
        assert_eq!(removals[0], (0, 40));
    }

    #[test]
    fn if_else_with_truthy_condition() {
        let ast = vec![Node::If(crate::syntax::ast::IfNode {
            condition: Expression::Path(Path::field("premium")),
            then_branch: vec![make_var_node("premium_msg", 20, 35)],
            else_branch: Some(vec![make_var_node("standard_msg", 50, 66)]),
            span: Span::new("test", 0, 80),
        })];
        let ctx = Context::from_json(json!({
            "premium": true,
            "premium_msg": "VIP",
            "standard_msg": "Standard"
        }));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements.len(), 1);
        assert_eq!(replacements[0].replacement, "VIP");
    }

    #[test]
    fn if_else_with_falsy_condition() {
        let ast = vec![Node::If(crate::syntax::ast::IfNode {
            condition: Expression::Path(Path::field("premium")),
            then_branch: vec![make_var_node("premium_msg", 20, 35)],
            else_branch: Some(vec![make_var_node("standard_msg", 50, 66)]),
            span: Span::new("test", 0, 80),
        })];
        let ctx = Context::from_json(json!({
            "premium": false,
            "premium_msg": "VIP",
            "standard_msg": "Standard"
        }));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements.len(), 1);
        assert_eq!(replacements[0].replacement, "Standard");
    }

    #[test]
    fn if_with_not_expression() {
        let ast = vec![Node::If(crate::syntax::ast::IfNode {
            condition: Expression::Not(Box::new(Expression::Path(Path::field("disabled")))),
            then_branch: vec![make_var_node("msg", 20, 27)],
            else_branch: None,
            span: Span::new("test", 0, 40),
        })];
        let ctx = Context::from_json(json!({"disabled": false, "msg": "Enabled"}));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements.len(), 1);
        assert_eq!(replacements[0].replacement, "Enabled");
    }

    #[test]
    fn nested_if_blocks() {
        let inner_if = Node::If(crate::syntax::ast::IfNode {
            condition: Expression::Path(Path::field("vip")),
            then_branch: vec![make_var_node("vip_msg", 40, 51)],
            else_branch: None,
            span: Span::new("test", 30, 60),
        });

        let ast = vec![Node::If(crate::syntax::ast::IfNode {
            condition: Expression::Path(Path::field("active")),
            then_branch: vec![inner_if],
            else_branch: None,
            span: Span::new("test", 0, 70),
        })];

        let ctx = Context::from_json(json!({
            "active": true,
            "vip": true,
            "vip_msg": "VIP Content"
        }));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements.len(), 1);
        assert_eq!(replacements[0].replacement, "VIP Content");
    }

    // ── For tests ────────────────────────────────────────────────────────────

    #[test]
    fn for_empty_array_emits_block_removal() {
        let ast = vec![Node::For(crate::syntax::ast::ForNode {
            item_name: "item".to_string(),
            iterable: Expression::Path(Path::field("items")),
            body: vec![],
            span: Span::new("test", 0, 30),
        })];
        let ctx = Context::from_json(json!({"items": []}));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        // Empty array → whole block removed.
        assert_eq!(plan.block_removals().len(), 1);
        assert_eq!(plan.loop_expansions().len(), 0);
    }

    #[test]
    fn for_missing_iterable_emits_removal() {
        let ast = vec![Node::For(crate::syntax::ast::ForNode {
            item_name: "item".to_string(),
            iterable: Expression::Path(Path::field("missing")),
            body: vec![],
            span: Span::new("test", 0, 30),
        })];
        let ctx = Context::from_json(json!({}));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        // Missing → treated as empty → block removal.
        assert_eq!(plan.block_removals().len(), 1);
        assert_eq!(plan.loop_expansions().len(), 0);
    }

    #[test]
    fn for_non_array_returns_error() {
        let ast = vec![Node::For(crate::syntax::ast::ForNode {
            item_name: "item".to_string(),
            iterable: Expression::Path(Path::field("name")),
            body: vec![],
            span: Span::new("test", 0, 30),
        })];
        let ctx = Context::from_json(json!({"name": "Ada"}));
        let opts = TemplateOptions::default();

        let result = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane());
        assert!(result.is_err());
    }

    #[test]
    fn for_produces_loop_expansion_per_element() {
        // Tags on their own paragraphs: 0..23 | 23..36 | 36..48.
        let plane =
            plane_from_paragraphs(&["{% for item in items %}", "{{item.name}}", "{% endfor %}"]);
        let body_var = make_var_node("item.name", 23, 36);
        let ast = vec![Node::For(crate::syntax::ast::ForNode {
            item_name: "item".to_string(),
            iterable: Expression::Path(Path::field("items")),
            body: vec![body_var],
            span: Span::new("test", 0, 48),
        })];
        let ctx = Context::from_json(json!({
            "items": [{"name": "Keyboard"}, {"name": "Mouse"}]
        }));
        let opts = TemplateOptions::default();

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &plane).unwrap();

        let expansions = plan.loop_expansions();
        assert_eq!(expansions.len(), 1);
        assert_eq!(expansions[0].iterations.len(), 2);
        assert_eq!(expansions[0].iterations[0].item_name, "item");
        assert_eq!(
            expansions[0].iterations[0].item_value,
            json!({"name": "Keyboard"})
        );
        assert_eq!(
            expansions[0].iterations[1].item_value,
            json!({"name": "Mouse"})
        );
    }

    #[test]
    fn for_null_iterable_treated_as_empty() {
        let ast = vec![Node::For(crate::syntax::ast::ForNode {
            item_name: "item".to_string(),
            iterable: Expression::Path(Path::field("items")),
            body: vec![],
            span: Span::new("test", 0, 30),
        })];
        let ctx = Context::from_json(json!({"items": null}));
        let opts = TemplateOptions::default();

        let plan =
            evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml", &empty_plane()).unwrap();

        assert_eq!(plan.block_removals().len(), 1);
        assert_eq!(plan.loop_expansions().len(), 0);
    }

    // ── EvalScope tests ──────────────────────────────────────────────────────

    #[test]
    fn scope_resolves_outer_context() {
        let ctx = Context::from_json(json!({"name": "Ada"}));
        let scope = EvalScope::new(&ctx);
        let path = Path::field("name");
        let val = scope.resolve_path(&path).unwrap();
        assert_eq!(val, Some(&json!("Ada")));
    }

    #[test]
    fn scope_resolves_loop_item_by_name() {
        let ctx = Context::from_json(json!({}));
        let item = json!({"label": "Rust"});
        let scope = EvalScope::for_item(&ctx, "tag", &item);

        let path = Path::new(vec![
            PathSegment::Field("tag".to_string()),
            PathSegment::Field("label".to_string()),
        ]);
        let val = scope.resolve_path(&path).unwrap();
        assert_eq!(val, Some(&json!("Rust")));
    }

    #[test]
    fn scope_resolves_current_item() {
        let ctx = Context::from_json(json!({}));
        let item = json!("hello");
        let scope = EvalScope::for_item(&ctx, "x", &item);

        let path = Path::current();
        let val = scope.resolve_path(&path).unwrap();
        assert_eq!(val, Some(&json!("hello")));
    }

    #[test]
    fn scope_current_outside_loop_errors() {
        let ctx = Context::from_json(json!({}));
        let scope = EvalScope::new(&ctx);
        let path = Path::current();
        assert!(scope.resolve_path(&path).is_err());
    }

    #[test]
    fn scope_item_name_falls_through_to_outer_for_unmatched_field() {
        let ctx = Context::from_json(json!({"name": "outer"}));
        let item = json!({"x": 1});
        let scope = EvalScope::for_item(&ctx, "item", &item);

        let path = Path::field("name");
        let val = scope.resolve_path(&path).unwrap();
        assert_eq!(val, Some(&json!("outer")));
    }
}
