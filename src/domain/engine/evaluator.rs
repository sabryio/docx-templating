//! Evaluation from a bound template to a resolved plan tree.
//!
//! The evaluator walks the bound block tree and the inline content that sits
//! between the blocks. Text offsets decide which content belongs to which
//! region, so a nested block owns everything inside its own tag span.
//!
//! Coordinates are the delicate part. A plan applies to a subtree: the whole
//! document at the top, or a clone of one loop body inside a repeat. A
//! [`Frame`] records the container a plan is rooted at and the logical position
//! where the cloned body starts, so every path and range can be produced in the
//! coordinates of the plan it lands in. Iteration plans are built directly in
//! those local coordinates; nothing is translated after the fact.

use std::ops::Range;

use serde_json::Value;

use crate::context::Context;
use crate::domain::binding::{Block, BlockKind, BoundTemplate, InlineContent};
use crate::domain::document::projection::ProjectionError;
use crate::domain::document::{Document, Element, Node, Role};
use crate::domain::placement::{Placement, classify_block};
use crate::domain::plan::{Edit, InlineFragment, NodePath, Plan, TextTarget};
use crate::filters::FilterRegistry;
use crate::options::{LineBreakPolicy, MissingValuePolicy, TemplateOptions};
use crate::syntax::ast::{
    ArithmeticOperator, ComparisonOperator, Expression, FilterCall, ForNode, IfNode, Literal,
    LogicalOperator, Node as AstNode, Path, PathSegment,
};

use super::conversion::{type_name, value_to_string};
use super::error::RenderError;
use super::path::{format_path, resolve_path};
use super::truthiness::is_truthy;

/// Evaluate a bound template against a context and options.
pub(crate) fn evaluate(
    document: &Document,
    bound: &BoundTemplate,
    context: &Context,
    options: &TemplateOptions,
) -> Result<Plan, RenderError> {
    Evaluator::new(document, bound, context, options).run()
}

/// Options lowered once, so no later stage reads `TemplateOptions`.
#[derive(Debug, Clone, Copy)]
struct Options {
    missing: MissingValuePolicy,
    line_break: LineBreakPolicy,
    preserve_whitespace: bool,
}

impl From<&TemplateOptions> for Options {
    fn from(options: &TemplateOptions) -> Self {
        Self {
            missing: options.missing_value_policy,
            line_break: options.line_break_policy,
            preserve_whitespace: options.preserve_whitespace,
        }
    }
}

/// One loop item in the scope stack.
#[derive(Debug, Clone)]
struct LoopItem<'a> {
    name: String,
    value: &'a Value,
    index: usize,
    len: usize,
}

/// A value resolved against a scope.
#[derive(Debug)]
enum Resolved<'a> {
    /// Borrowed from the context or a loop item.
    Borrowed(&'a Value),
    /// Computed, such as loop metadata.
    Owned(Value),
}

impl Resolved<'_> {
    fn value(&self) -> &Value {
        match self {
            Resolved::Borrowed(value) => value,
            Resolved::Owned(value) => value,
        }
    }
}

/// The scope stack for one evaluation path.
#[derive(Debug, Clone)]
struct EvalScope<'a> {
    root: &'a Value,
    items: Vec<LoopItem<'a>>,
}

impl<'a> EvalScope<'a> {
    fn new(root: &'a Value) -> Self {
        Self {
            root,
            items: Vec::new(),
        }
    }

    /// Push an item that may be shorter lived than the items above it.
    ///
    /// A filtered iterable is owned by the loop that evaluates it, so its
    /// values are borrowed only for that loop body.
    fn child<'b>(&'b self, item: LoopItem<'b>) -> EvalScope<'b> {
        let mut items = Vec::with_capacity(self.items.len() + 1);
        for existing in &self.items {
            items.push(LoopItem {
                name: existing.name.clone(),
                value: existing.value,
                index: existing.index,
                len: existing.len,
            });
        }
        items.push(item);
        EvalScope {
            root: self.root,
            items,
        }
    }

    fn innermost(&self) -> Option<&LoopItem<'a>> {
        self.items.last()
    }

    /// Resolve a path, checking loop items before the context root.
    fn resolve(&self, path: &Path) -> Result<Option<Resolved<'a>>, RenderError> {
        if let [segment] = path.segments.as_slice() {
            match segment {
                PathSegment::Current => {
                    let item = self
                        .innermost()
                        .ok_or(RenderError::CurrentItemOutsideLoop)?;
                    return Ok(Some(Resolved::Borrowed(item.value)));
                }
                PathSegment::Field(name) if name.starts_with('@') => {
                    let item = self
                        .innermost()
                        .ok_or_else(|| RenderError::MetaOutsideLoop { name: name.clone() })?;
                    return Ok(Some(Resolved::Owned(meta_value(name, item)?)));
                }
                _ => {}
            }
        }

        if let Some(PathSegment::Field(name)) = path.segments.first() {
            for item in self.items.iter().rev() {
                if &item.name != name {
                    continue;
                }
                if path.segments.len() == 1 {
                    return Ok(Some(Resolved::Borrowed(item.value)));
                }
                let tail = Path::new(path.segments.get(1..).unwrap_or_default().to_vec());
                return resolve_path(item.value, &tail).map(|value| value.map(Resolved::Borrowed));
            }
        }

        resolve_path(self.root, path).map(|value| value.map(Resolved::Borrowed))
    }
}

fn meta_value(name: &str, item: &LoopItem<'_>) -> Result<Value, RenderError> {
    match name {
        "@index" => Ok(Value::from(item.index)),
        "@first" => Ok(Value::Bool(item.index == 0)),
        "@last" => Ok(Value::Bool(item.index + 1 == item.len)),
        other => Err(RenderError::UnsupportedBlockPlacement {
            message: format!("unknown loop metadata '{other}'"),
            part: None,
        }),
    }
}

/// A resolved iterable: borrowed from the context, owned after a filter, or
/// empty.
#[derive(Debug, Clone)]
enum Iterable<'a> {
    Borrowed(&'a [Value]),
    Owned(Vec<Value>),
    Empty,
}

impl<'a> Iterable<'a> {
    fn len(&self) -> usize {
        match self {
            Iterable::Borrowed(items) => items.len(),
            Iterable::Owned(items) => items.len(),
            Iterable::Empty => 0,
        }
    }

    fn iter(&self) -> std::slice::Iter<'_, Value> {
        match self {
            Iterable::Borrowed(items) => items.iter(),
            Iterable::Owned(items) => items.iter(),
            Iterable::Empty => [].iter(),
        }
    }
}

/// The inline `for` tag that makes a table row a cloning unit.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SpecialFor {
    /// Index into [`BoundTemplate::paragraphs`].
    paragraph: usize,
    /// The tag span, relative to the paragraph text.
    span: Range<usize>,
    /// Absolute text offset of the tag, used to pick the first one.
    order: usize,
}

/// A table row whose inline `for` loop clones the whole row.
#[derive(Debug, Clone)]
struct SpecialRow {
    /// The row's sibling index in its table.
    row_index: usize,
    /// The table path from the document root.
    table_path: Vec<usize>,
    /// The row text range in the concatenated text.
    text_span: Range<usize>,
    /// The loop variable name.
    item: String,
    /// The iterable expression.
    iterable: Expression,
    /// The tag that drives the clone.
    driver: SpecialFor,
}

/// The kind of logical unit a range counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Blocks,
    Rows,
}

/// The coordinates of the plan currently being built.
#[derive(Debug, Clone, Copy)]
enum Frame<'a> {
    /// The whole document. Paths are already absolute.
    Root,
    /// A clone of a loop body. Paths are relative to the cloned container.
    Body {
        /// The container element the body was taken from.
        container: &'a Element,
        /// The absolute path of that container.
        container_path: &'a [usize],
        /// Whether the body units are blocks or rows.
        unit: Unit,
        /// The logical index in the container where the body starts.
        body_start: usize,
    },
}

impl Frame<'_> {
    /// Map an absolute path into the current plan's coordinates.
    fn localize(&self, path: &[usize]) -> Option<Vec<usize>> {
        match self {
            Frame::Root => Some(path.to_vec()),
            Frame::Body {
                container,
                container_path,
                unit,
                body_start,
            } => {
                let rest = path.strip_prefix(*container_path)?;
                if rest.is_empty() {
                    return Some(Vec::new());
                }
                let first = *rest.first()?;
                let index = logical_index(container, *unit, first).checked_sub(*body_start)?;
                let mut out = Vec::with_capacity(rest.len());
                out.push(index);
                out.extend_from_slice(rest.get(1..).unwrap_or_default());
                Some(out)
            }
        }
    }

    /// Map an absolute logical range into the current plan's coordinates.
    ///
    /// Only a range directly inside the frame's container shifts; a range in a
    /// deeper container is copied verbatim with that container.
    fn localize_range(&self, parent: &[usize], range: &Range<usize>) -> Option<Range<usize>> {
        match self {
            Frame::Root => Some(range.clone()),
            Frame::Body {
                container_path,
                body_start,
                ..
            } => {
                if parent == *container_path {
                    Some(
                        range.start.checked_sub(*body_start)?
                            ..range.end.checked_sub(*body_start)?,
                    )
                } else {
                    Some(range.clone())
                }
            }
        }
    }
}

/// The evaluator, with the rows that drive inline loops found once per render.
struct Evaluator<'a> {
    document: &'a Document,
    bound: &'a BoundTemplate,
    context: &'a Context,
    options: Options,
    filters: &'a FilterRegistry,
    special_rows: Vec<SpecialRow>,
}

impl<'a> Evaluator<'a> {
    fn new(
        document: &'a Document,
        bound: &'a BoundTemplate,
        context: &'a Context,
        options: &'a TemplateOptions,
    ) -> Self {
        Self {
            document,
            bound,
            context,
            options: Options::from(options),
            filters: &options.filters,
            special_rows: find_special_rows(bound),
        }
    }

    fn run(&self) -> Result<Plan, RenderError> {
        let scope = EvalScope::new(self.context.root());
        let span = 0..self.bound.text().len();
        let edits = self.evaluate_span(span, self.bound.blocks(), &Frame::Root, &scope)?;
        self.plan(edits)
    }

    /// Evaluate everything inside one text span that is not owned by a block.
    fn evaluate_span(
        &self,
        span: Range<usize>,
        blocks: &[Block],
        frame: &Frame<'_>,
        scope: &EvalScope<'_>,
    ) -> Result<Vec<Edit>, RenderError> {
        let mut edits = Vec::new();

        let blocks: Vec<&Block> = blocks
            .iter()
            .filter(|block| within(&span, &full_span(block)))
            .collect();

        let specials: Vec<&SpecialRow> = self
            .special_rows
            .iter()
            .filter(|row| {
                within(&span, &row.text_span)
                    && !blocks
                        .iter()
                        .any(|block| within(&full_span(block), &row.text_span))
            })
            .collect();

        for content in self.bound.inline() {
            let Some(paragraph) = self.bound.paragraphs().get(content.paragraph) else {
                continue;
            };
            let range = paragraph.text_start..paragraph.text_end;
            if !within(&span, &range) {
                continue;
            }
            if blocks.iter().any(|block| within(&full_span(block), &range)) {
                continue;
            }
            if specials.iter().any(|row| within(&row.text_span, &range)) {
                continue;
            }
            edits.extend(self.evaluate_inline(content, frame, scope, None)?);
        }

        for row in &specials {
            edits.extend(self.evaluate_special_row(row, &blocks, frame, scope)?);
        }

        for block in &blocks {
            if specials
                .iter()
                .any(|row| within(&row.text_span, &full_span(block)))
            {
                continue;
            }
            edits.extend(self.evaluate_block(block, frame, scope)?);
        }

        Ok(edits)
    }

    fn evaluate_block(
        &self,
        block: &Block,
        frame: &Frame<'_>,
        scope: &EvalScope<'_>,
    ) -> Result<Vec<Edit>, RenderError> {
        let placement =
            classify_block(self.document, block, self.bound.part()).map_err(|error| {
                RenderError::UnsupportedBlockPlacement {
                    message: error.to_string(),
                    part: Some(self.bound.part().to_owned()),
                }
            })?;

        match placement {
            Placement::BlockRange { parent, body, .. } => {
                self.evaluate_loop(block, &parent, &body, Unit::Blocks, frame, scope)
            }
            Placement::RowRange { table, body, .. } => {
                self.evaluate_loop(block, &table, &body, Unit::Rows, frame, scope)
            }
            Placement::ConditionalBlocks { parent, .. } => {
                self.evaluate_conditional(block, &parent, Unit::Blocks, frame, scope)
            }
            Placement::ConditionalRows { table, .. } => {
                self.evaluate_conditional(block, &table, Unit::Rows, frame, scope)
            }
            Placement::SingleRow { .. } | Placement::ConditionalInline { .. } => {
                Err(self.invalid("a structural block cannot have an inline placement"))
            }
        }
    }

    fn evaluate_loop(
        &self,
        block: &Block,
        container_path: &[usize],
        body: &Range<usize>,
        unit: Unit,
        frame: &Frame<'_>,
        scope: &EvalScope<'_>,
    ) -> Result<Vec<Edit>, RenderError> {
        let BlockKind::Loop { item, iterable } = &block.kind else {
            return Err(self.invalid("a loop placement belongs to a non loop block"));
        };

        let array = self.resolve_iterable(iterable, scope)?;
        let container = self.container(container_path)?;
        let body_start = logical_index(container, unit, body.start);
        let child_frame = Frame::Body {
            container,
            container_path,
            unit,
            body_start,
        };
        let body_span = block.open.span.end..block.close.span.start;

        let mut iterations = Vec::with_capacity(array.len());
        for (index, value) in array.iter().enumerate() {
            let child_scope = scope.child(LoopItem {
                name: item.clone(),
                value,
                index,
                len: array.len(),
            });
            let edits = self.evaluate_span(
                body_span.clone(),
                &block.children,
                &child_frame,
                &child_scope,
            )?;
            iterations.push(self.plan(edits)?);
        }

        let parent = self.localize(frame, container_path)?;
        let logical = logical_range(container, unit, body);
        let range = self.localize_range(frame, container_path, &logical)?;
        let mut edits = vec![match unit {
            Unit::Blocks => Edit::RepeatBlocks {
                parent: NodePath::new(parent),
                range,
                iterations,
            },
            Unit::Rows => Edit::RepeatRows {
                parent: NodePath::new(parent),
                range,
                iterations,
            },
        }];
        edits.extend(self.marker_removals(block, container_path, container, unit, frame)?);
        Ok(edits)
    }

    fn evaluate_conditional(
        &self,
        block: &Block,
        container_path: &[usize],
        unit: Unit,
        frame: &Frame<'_>,
        scope: &EvalScope<'_>,
    ) -> Result<Vec<Edit>, RenderError> {
        let BlockKind::Conditional {
            condition, elifs, ..
        } = &block.kind
        else {
            return Err(self.invalid("a conditional placement belongs to a non conditional block"));
        };

        let mut winning: Option<usize> = None;
        if is_truthy(&self.evaluate_condition(condition, scope)?) {
            winning = Some(0);
        } else {
            for (index, elif_condition) in elifs.iter().enumerate() {
                if is_truthy(&self.evaluate_condition(elif_condition, scope)?) {
                    winning = Some(index + 1);
                    break;
                }
            }
            if winning.is_none() && block.else_site.is_some() {
                winning = Some(elifs.len() + 1);
            }
        }

        let container = self.container(container_path)?;

        let mut boundaries: Vec<usize> = block
            .elif_sites
            .iter()
            .map(|site| site.span.start)
            .collect();
        if let Some(site) = &block.else_site {
            boundaries.push(site.span.start);
        }

        let winning_span = match winning {
            None => 0..0,
            Some(0) => {
                block.open.span.end
                    ..boundaries
                        .first()
                        .copied()
                        .unwrap_or(block.close.span.start)
            }
            Some(branch) if branch <= block.elif_sites.len() => {
                let end = boundaries
                    .get(branch)
                    .copied()
                    .unwrap_or(block.close.span.start);
                block
                    .elif_sites
                    .get(branch - 1)
                    .map_or(0..0, |site| site.span.end..end)
            }
            Some(_) => block
                .else_site
                .as_ref()
                .map_or(0..0, |site| site.span.end..block.close.span.start),
        };

        let mut edits = self.evaluate_span(winning_span, &block.children, frame, scope)?;
        edits.extend(self.conditional_removals(
            block,
            container_path,
            container,
            unit,
            winning,
            frame,
        )?);
        Ok(edits)
    }

    fn evaluate_special_row(
        &self,
        row: &SpecialRow,
        blocks: &[&Block],
        frame: &Frame<'_>,
        scope: &EvalScope<'_>,
    ) -> Result<Vec<Edit>, RenderError> {
        let array = self.resolve_iterable(&row.iterable, scope)?;
        let container = self.container(&row.table_path)?;
        let body_start = logical_index(container, Unit::Rows, row.row_index);
        let child_frame = Frame::Body {
            container,
            container_path: &row.table_path,
            unit: Unit::Rows,
            body_start,
        };
        let row_blocks: Vec<&Block> = blocks
            .iter()
            .copied()
            .filter(|block| within(&row.text_span, &full_span(block)))
            .collect();

        let mut iterations = Vec::with_capacity(array.len());
        for (index, value) in array.iter().enumerate() {
            let child_scope = scope.child(LoopItem {
                name: row.item.clone(),
                value,
                index,
                len: array.len(),
            });
            let mut edits = Vec::new();

            for content in self.bound.inline() {
                let Some(paragraph) = self.bound.paragraphs().get(content.paragraph) else {
                    continue;
                };
                let range = paragraph.text_start..paragraph.text_end;
                if !within(&row.text_span, &range) {
                    continue;
                }
                if row_blocks
                    .iter()
                    .any(|block| within(&full_span(block), &range))
                {
                    continue;
                }
                edits.extend(self.evaluate_inline(
                    content,
                    &child_frame,
                    &child_scope,
                    Some(&row.driver),
                )?);
            }

            for block in &row_blocks {
                edits.extend(self.evaluate_block(block, &child_frame, &child_scope)?);
            }

            iterations.push(self.plan(edits)?);
        }

        let parent = self.localize(frame, &row.table_path)?;
        let logical = logical_index(container, Unit::Rows, row.row_index)
            ..logical_index(container, Unit::Rows, row.row_index) + 1;
        let range = self.localize_range(frame, &row.table_path, &logical)?;

        Ok(vec![Edit::RepeatRows {
            parent: NodePath::new(parent),
            range,
            iterations,
        }])
    }

    fn evaluate_inline(
        &self,
        content: &InlineContent,
        frame: &Frame<'_>,
        scope: &EvalScope<'_>,
        special: Option<&SpecialFor>,
    ) -> Result<Vec<Edit>, RenderError> {
        let mut edits = Vec::new();

        for node in &content.nodes {
            match node {
                AstNode::Text(_) => {}
                AstNode::Comment(comment) => {
                    edits.push(self.replace(
                        content,
                        comment.span.start..comment.span.end,
                        Vec::new(),
                        frame,
                    )?);
                }
                AstNode::Variable(variable) => {
                    let fragments = self.fragments(&variable.expression, scope)?;
                    edits.push(self.replace(
                        content,
                        variable.span.start..variable.span.end,
                        fragments,
                        frame,
                    )?);
                }
                AstNode::If(if_node) => {
                    let branch = self.choose_branch(if_node, scope)?;
                    let fragments = self.render_nodes(content.paragraph, branch, scope, special)?;
                    edits.push(self.replace(
                        content,
                        if_node.span.start..if_node.span.end,
                        fragments,
                        frame,
                    )?);
                }
                AstNode::For(for_node) => {
                    let fragments = self.render_for(content.paragraph, for_node, scope, special)?;
                    edits.push(self.replace(
                        content,
                        for_node.span.start..for_node.span.end,
                        fragments,
                        frame,
                    )?);
                }
            }
        }

        Ok(edits)
    }

    fn render_nodes(
        &self,
        paragraph: usize,
        nodes: &[AstNode],
        scope: &EvalScope<'_>,
        special: Option<&SpecialFor>,
    ) -> Result<Vec<InlineFragment>, RenderError> {
        let mut fragments = Vec::new();
        for node in nodes {
            match node {
                AstNode::Text(text) => fragments.push(InlineFragment::Text(text.text.clone())),
                AstNode::Comment(_) => {}
                AstNode::Variable(variable) => {
                    fragments.extend(self.fragments(&variable.expression, scope)?);
                }
                AstNode::If(if_node) => {
                    let branch = self.choose_branch(if_node, scope)?;
                    fragments.extend(self.render_nodes(paragraph, branch, scope, special)?);
                }
                AstNode::For(for_node) => {
                    fragments.extend(self.render_for(paragraph, for_node, scope, special)?);
                }
            }
        }
        Ok(fragments)
    }

    fn render_for(
        &self,
        paragraph: usize,
        for_node: &ForNode,
        scope: &EvalScope<'_>,
        special: Option<&SpecialFor>,
    ) -> Result<Vec<InlineFragment>, RenderError> {
        if is_special(paragraph, for_node, special) {
            return self.render_nodes(paragraph, &for_node.body, scope, special);
        }

        let array = self.resolve_iterable(&for_node.iterable, scope)?;
        let mut fragments = Vec::new();
        for (index, value) in array.iter().enumerate() {
            let child = scope.child(LoopItem {
                name: for_node.item_name.clone(),
                value,
                index,
                len: array.len(),
            });
            fragments.extend(self.render_nodes(paragraph, &for_node.body, &child, special)?);
        }
        Ok(fragments)
    }

    fn choose_branch<'b>(
        &self,
        if_node: &'b IfNode,
        scope: &EvalScope<'_>,
    ) -> Result<&'b [AstNode], RenderError> {
        let value = self.evaluate_condition(&if_node.condition, scope)?;
        if is_truthy(&value) {
            return Ok(&if_node.then_branch);
        }

        for branch in &if_node.elif_branches {
            let value = self.evaluate_condition(&branch.condition, scope)?;
            if is_truthy(&value) {
                return Ok(&branch.body);
            }
        }

        Ok(if_node.else_branch.as_deref().unwrap_or(&[]))
    }

    fn evaluate_condition(
        &self,
        expression: &Expression,
        scope: &EvalScope<'_>,
    ) -> Result<Value, RenderError> {
        Ok(self
            .evaluate_value(expression, scope)?
            .unwrap_or(Value::Null))
    }

    /// Evaluate an expression to a value.
    ///
    /// A missing path becomes `Null` when filters are present, so a filter such
    /// as `default` can supply a replacement. A bare missing path stays `None`
    /// and is handled by the missing value policy at the call site.
    fn evaluate_value(
        &self,
        expression: &Expression,
        scope: &EvalScope<'_>,
    ) -> Result<Option<Value>, RenderError> {
        match expression {
            Expression::Path(path) => Ok(scope
                .resolve(path)?
                .map(|resolved| resolved.value().clone())),
            Expression::Literal(literal) => Ok(Some(self.literal_value(literal)?)),
            Expression::Filter(filter) => {
                let mut value = self
                    .evaluate_value(&filter.value, scope)?
                    .unwrap_or(Value::Null);
                for call in &filter.filters {
                    value = self.apply_filter(call, value)?;
                }
                Ok(Some(value))
            }
            Expression::Not(inner) => {
                let value = self.evaluate_value(inner, scope)?.unwrap_or(Value::Null);
                Ok(Some(Value::Bool(!is_truthy(&value))))
            }
            Expression::Comparison(comparison) => {
                let left = self
                    .evaluate_value(&comparison.left, scope)?
                    .unwrap_or(Value::Null);
                let right = self
                    .evaluate_value(&comparison.right, scope)?
                    .unwrap_or(Value::Null);
                Ok(Some(Value::Bool(self.compare(
                    &left,
                    comparison.operator,
                    &right,
                )?)))
            }
            Expression::Logical(logical) => {
                let left = self
                    .evaluate_value(&logical.left, scope)?
                    .unwrap_or(Value::Null);
                match logical.operator {
                    LogicalOperator::And if !is_truthy(&left) => {
                        return Ok(Some(Value::Bool(false)));
                    }
                    LogicalOperator::Or if is_truthy(&left) => {
                        return Ok(Some(Value::Bool(true)));
                    }
                    LogicalOperator::And | LogicalOperator::Or => {}
                }

                let right = self
                    .evaluate_value(&logical.right, scope)?
                    .unwrap_or(Value::Null);
                Ok(Some(Value::Bool(is_truthy(&right))))
            }
            Expression::Arithmetic(arithmetic) => {
                let left = self
                    .evaluate_value(&arithmetic.left, scope)?
                    .unwrap_or(Value::Null);
                let right = self
                    .evaluate_value(&arithmetic.right, scope)?
                    .unwrap_or(Value::Null);
                Ok(Some(self.arithmetic(&left, arithmetic.operator, &right)?))
            }
            Expression::Negate(inner) => {
                let value = self.evaluate_value(inner, scope)?.unwrap_or(Value::Null);
                Ok(Some(self.negate(&value)?))
            }
        }
    }

    /// Turn a literal written in the template into a JSON value.
    fn literal_value(&self, literal: &Literal) -> Result<Value, RenderError> {
        match literal {
            Literal::String(text) => Ok(Value::String(text.clone())),
            Literal::Bool(value) => Ok(Value::Bool(*value)),
            Literal::Null => Ok(Value::Null),
            Literal::Number(raw) => {
                if let Ok(Value::Number(number)) = serde_json::from_str::<Value>(raw) {
                    return Ok(Value::Number(number));
                }
                let number = raw
                    .parse::<f64>()
                    .ok()
                    .and_then(serde_json::Number::from_f64)
                    .ok_or_else(|| RenderError::InvalidLiteral {
                        literal: raw.clone(),
                        part: Some(self.bound.part().to_owned()),
                    })?;
                Ok(Value::Number(number))
            }
        }
    }

    /// Compare two values.
    fn compare(
        &self,
        left: &Value,
        operator: ComparisonOperator,
        right: &Value,
    ) -> Result<bool, RenderError> {
        match operator {
            ComparisonOperator::Equal => Ok(values_equal(left, right)),
            ComparisonOperator::NotEqual => Ok(!values_equal(left, right)),
            ComparisonOperator::Less
            | ComparisonOperator::LessEqual
            | ComparisonOperator::Greater
            | ComparisonOperator::GreaterEqual => {
                let ordering = match (left, right) {
                    (Value::Number(left), Value::Number(right)) => compare_numbers(left, right),
                    (Value::String(left), Value::String(right)) => Some(left.cmp(right)),
                    _ => {
                        return Err(RenderError::InvalidComparison {
                            operator: operator.as_str().to_owned(),
                            left: type_name(left).to_owned(),
                            right: type_name(right).to_owned(),
                            part: Some(self.bound.part().to_owned()),
                        });
                    }
                };
                let ordering = ordering.ok_or_else(|| RenderError::InvalidComparison {
                    operator: operator.as_str().to_owned(),
                    left: type_name(left).to_owned(),
                    right: type_name(right).to_owned(),
                    part: Some(self.bound.part().to_owned()),
                })?;
                Ok(match operator {
                    ComparisonOperator::Less => ordering == std::cmp::Ordering::Less,
                    ComparisonOperator::LessEqual => ordering != std::cmp::Ordering::Greater,
                    ComparisonOperator::Greater => ordering == std::cmp::Ordering::Greater,
                    ComparisonOperator::GreaterEqual => ordering != std::cmp::Ordering::Less,
                    ComparisonOperator::Equal | ComparisonOperator::NotEqual => false,
                })
            }
        }
    }

    /// Apply an arithmetic operator to two values.
    fn arithmetic(
        &self,
        left: &Value,
        operator: ArithmeticOperator,
        right: &Value,
    ) -> Result<Value, RenderError> {
        let (Value::Number(left), Value::Number(right)) = (left, right) else {
            let actual = if matches!(left, Value::Number(_)) {
                right
            } else {
                left
            };
            return Err(RenderError::ArithmeticType {
                operator: operator.as_str().to_owned(),
                actual: type_name(actual).to_owned(),
                part: Some(self.bound.part().to_owned()),
            });
        };

        if matches!(
            operator,
            ArithmeticOperator::Divide | ArithmeticOperator::Remainder
        ) && is_zero(right)
        {
            return Err(RenderError::DivisionByZero {
                operator: operator.as_str().to_owned(),
                part: Some(self.bound.part().to_owned()),
            });
        }

        if let (Some(left), Some(right)) = (left.as_i64(), right.as_i64())
            && let Some(result) = integer_arithmetic(left, operator, right)
        {
            return Ok(Value::Number(result.into()));
        }

        let (Some(left), Some(right)) = (left.as_f64(), right.as_f64()) else {
            return Err(RenderError::ArithmeticType {
                operator: operator.as_str().to_owned(),
                actual: "a number outside the supported range".to_owned(),
                part: Some(self.bound.part().to_owned()),
            });
        };

        let result = match operator {
            ArithmeticOperator::Add => left + right,
            ArithmeticOperator::Subtract => left - right,
            ArithmeticOperator::Multiply => left * right,
            ArithmeticOperator::Divide => left / right,
            ArithmeticOperator::Remainder => left % right,
        };

        let number = serde_json::Number::from_f64(result).ok_or_else(|| {
            RenderError::ArithmeticOverflow {
                operator: operator.as_str().to_owned(),
                part: Some(self.bound.part().to_owned()),
            }
        })?;
        Ok(Value::Number(number))
    }

    /// Negate a number.
    fn negate(&self, value: &Value) -> Result<Value, RenderError> {
        let Value::Number(number) = value else {
            return Err(RenderError::ArithmeticType {
                operator: "-".to_owned(),
                actual: type_name(value).to_owned(),
                part: Some(self.bound.part().to_owned()),
            });
        };

        if let Some(integer) = number.as_i64()
            && let Some(negated) = integer.checked_neg()
        {
            return Ok(Value::Number(negated.into()));
        }

        let Some(float) = number.as_f64() else {
            return Err(RenderError::ArithmeticType {
                operator: "-".to_owned(),
                actual: "a number outside the supported range".to_owned(),
                part: Some(self.bound.part().to_owned()),
            });
        };

        let number = serde_json::Number::from_f64(-float).ok_or_else(|| {
            RenderError::ArithmeticOverflow {
                operator: "-".to_owned(),
                part: Some(self.bound.part().to_owned()),
            }
        })?;
        Ok(Value::Number(number))
    }

    /// Run one filter on a value.
    fn apply_filter(&self, call: &FilterCall, value: Value) -> Result<Value, RenderError> {
        let filter = self
            .filters
            .get(&call.name)
            .ok_or_else(|| RenderError::UnknownFilter {
                name: call.name.clone(),
                part: Some(self.bound.part().to_owned()),
            })?;
        filter(&value, call.argument.as_deref()).map_err(|error| RenderError::FilterFailed {
            name: call.name.clone(),
            message: error.to_string(),
            part: Some(self.bound.part().to_owned()),
        })
    }

    fn fragments(
        &self,
        expression: &Expression,
        scope: &EvalScope<'_>,
    ) -> Result<Vec<InlineFragment>, RenderError> {
        let path = match expression {
            Expression::Path(path) => Some(path),
            Expression::Filter(filter) => match filter.value.as_ref() {
                Expression::Path(path) => Some(path),
                _ => None,
            },
            Expression::Arithmetic(_) | Expression::Negate(_) => None,
            Expression::Literal(_) => {
                return Err(self.unsupported_expression(
                    "a literal cannot be inserted on its own; write a path to a context value",
                ));
            }
            Expression::Not(_) | Expression::Comparison(_) | Expression::Logical(_) => {
                return Err(self.unsupported_expression(
                    "a comparison or boolean expression cannot be inserted as text; use it in an if condition",
                ));
            }
        };

        let text = match self.evaluate_value(expression, scope)? {
            Some(value) => value_to_string(&value)?,
            None => match (path, self.options.missing) {
                (Some(path), MissingValuePolicy::Error) => {
                    return Err(RenderError::MissingValue {
                        path: format_path(path),
                        part: Some(self.bound.part().to_owned()),
                    });
                }
                (Some(path), MissingValuePolicy::KeepPlaceholder) => {
                    format!("{{{{{}}}}}", format_path(path))
                }
                _ => String::new(),
            },
        };

        Ok(self.lower(&text))
    }

    fn lower(&self, text: &str) -> Vec<InlineFragment> {
        let segments = split_lines(text);
        let mut fragments = Vec::with_capacity(segments.len() * 2);
        for (index, segment) in segments.into_iter().enumerate() {
            if index > 0 {
                fragments.push(match self.options.line_break {
                    LineBreakPolicy::InsertWordBreak => InlineFragment::LineBreak,
                    LineBreakPolicy::SplitParagraph => InlineFragment::ParagraphBreak,
                });
            }
            fragments.push(InlineFragment::Text(segment.to_owned()));
        }
        fragments
    }

    fn resolve_iterable<'b>(
        &self,
        expression: &Expression,
        scope: &EvalScope<'b>,
    ) -> Result<Iterable<'b>, RenderError> {
        match expression {
            Expression::Path(path) => match scope.resolve(path)? {
                None => Ok(Iterable::Empty),
                Some(Resolved::Borrowed(Value::Null)) => Ok(Iterable::Empty),
                Some(Resolved::Borrowed(Value::Array(items))) => Ok(Iterable::Borrowed(items)),
                Some(Resolved::Owned(Value::Null)) => Ok(Iterable::Empty),
                Some(other) => Err(RenderError::ExpectedIterable {
                    path: format_path(path),
                    actual: type_name(other.value()).to_owned(),
                    part: Some(self.bound.part().to_owned()),
                }),
            },
            Expression::Filter(filter) => {
                let value = self
                    .evaluate_value(expression, scope)?
                    .unwrap_or(Value::Null);
                match value {
                    Value::Null => Ok(Iterable::Empty),
                    Value::Array(items) => Ok(Iterable::Owned(items)),
                    other => {
                        let path = match filter.value.as_ref() {
                            Expression::Path(path) => format_path(path),
                            _ => "expression".to_owned(),
                        };
                        Err(RenderError::ExpectedIterable {
                            path,
                            actual: type_name(&other).to_owned(),
                            part: Some(self.bound.part().to_owned()),
                        })
                    }
                }
            }
            Expression::Not(_)
            | Expression::Comparison(_)
            | Expression::Logical(_)
            | Expression::Literal(_)
            | Expression::Arithmetic(_)
            | Expression::Negate(_) => {
                Err(self.unsupported_expression("only a path or a filtered path can be iterated"))
            }
        }
    }

    fn replace(
        &self,
        content: &InlineContent,
        span: Range<usize>,
        fragments: Vec<InlineFragment>,
        frame: &Frame<'_>,
    ) -> Result<Edit, RenderError> {
        let paragraph = self
            .bound
            .paragraphs()
            .get(content.paragraph)
            .ok_or_else(|| self.invalid("inline content belongs to no paragraph"))?;
        let slices =
            paragraph
                .projection
                .resolve(span.start, span.end)
                .map_err(|error| match error {
                    ProjectionError::TextSpansContainers { containers } => {
                        RenderError::TextSpansContainers {
                            part: self.bound.part().to_owned(),
                            paragraph: paragraph.path.clone(),
                            containers,
                        }
                    }
                })?;
        let path = self.localize(frame, &paragraph.path)?;
        Ok(Edit::ReplaceText {
            target: TextTarget {
                paragraph: NodePath::new(path),
                slices,
            },
            fragments,
            preserve_space: self.options.preserve_whitespace,
        })
    }

    fn conditional_removals(
        &self,
        block: &Block,
        container_path: &[usize],
        container: &Element,
        unit: Unit,
        winning: Option<usize>,
        frame: &Frame<'_>,
    ) -> Result<Vec<Edit>, RenderError> {
        let mut ranges: Vec<Range<usize>> = Vec::new();

        ranges.push(marker_logical(container, unit, block.open.index));

        // The then branch runs from the opening tag to the first separator.
        let then_end = block
            .elif_sites
            .first()
            .map(|site| site.index)
            .or_else(|| block.else_site.as_ref().map(|site| site.index))
            .unwrap_or(block.close.index);
        push_content(
            &mut ranges,
            container,
            unit,
            block.open.index + 1..then_end,
            winning == Some(0),
        );

        for (index, site) in block.elif_sites.iter().enumerate() {
            ranges.push(marker_logical(container, unit, site.index));
            let next = block
                .elif_sites
                .get(index + 1)
                .map(|site| site.index)
                .or_else(|| block.else_site.as_ref().map(|site| site.index))
                .unwrap_or(block.close.index);
            push_content(
                &mut ranges,
                container,
                unit,
                site.index + 1..next,
                winning == Some(index + 1),
            );
        }

        if let Some(site) = &block.else_site {
            ranges.push(marker_logical(container, unit, site.index));
            let else_wins = winning == Some(block.elif_sites.len() + 1);
            push_content(
                &mut ranges,
                container,
                unit,
                site.index + 1..block.close.index,
                else_wins,
            );
        }

        ranges.push(marker_logical(container, unit, block.close.index));

        let parent = self.localize(frame, container_path)?;
        let mut edits = Vec::with_capacity(ranges.len());
        for logical in ranges {
            let range = self.localize_range(frame, container_path, &logical)?;
            edits.push(match unit {
                Unit::Blocks => Edit::RemoveBlocks {
                    parent: NodePath::new(parent.clone()),
                    range,
                },
                Unit::Rows => Edit::RemoveRows {
                    parent: NodePath::new(parent.clone()),
                    range,
                },
            });
        }
        Ok(edits)
    }

    fn marker_removals(
        &self,
        block: &Block,
        container_path: &[usize],
        container: &Element,
        unit: Unit,
        frame: &Frame<'_>,
    ) -> Result<Vec<Edit>, RenderError> {
        let parent = self.localize(frame, container_path)?;
        let mut edits = Vec::with_capacity(2);
        for site in [&block.open, &block.close] {
            let logical = marker_logical(container, unit, site.index);
            let range = self.localize_range(frame, container_path, &logical)?;
            edits.push(match unit {
                Unit::Blocks => Edit::RemoveBlocks {
                    parent: NodePath::new(parent.clone()),
                    range,
                },
                Unit::Rows => Edit::RemoveRows {
                    parent: NodePath::new(parent.clone()),
                    range,
                },
            });
        }
        Ok(edits)
    }

    fn localize(&self, frame: &Frame<'_>, path: &[usize]) -> Result<Vec<usize>, RenderError> {
        frame
            .localize(path)
            .ok_or_else(|| RenderError::InvalidPlanTarget {
                path: path.to_vec(),
            })
    }

    fn localize_range(
        &self,
        frame: &Frame<'_>,
        parent: &[usize],
        range: &Range<usize>,
    ) -> Result<Range<usize>, RenderError> {
        frame
            .localize_range(parent, range)
            .ok_or_else(|| RenderError::InvalidPlanTarget {
                path: parent.to_vec(),
            })
    }

    fn container(&self, path: &[usize]) -> Result<&'a Element, RenderError> {
        self.document
            .root()
            .at(path)
            .ok_or_else(|| RenderError::InvalidPlanTarget {
                path: path.to_vec(),
            })
    }

    fn plan(&self, edits: Vec<Edit>) -> Result<Plan, RenderError> {
        Plan::new(edits).map_err(|error| RenderError::InvalidPlan {
            message: error.to_string(),
        })
    }

    fn invalid(&self, message: &str) -> RenderError {
        RenderError::UnsupportedBlockPlacement {
            message: message.to_owned(),
            part: Some(self.bound.part().to_owned()),
        }
    }

    fn unsupported_expression(&self, message: &str) -> RenderError {
        RenderError::ExpressionNotSupported {
            message: message.to_owned(),
            part: Some(self.bound.part().to_owned()),
        }
    }
}

/// Whether two values are equal, treating numeric spellings of the same number
/// as equal.
fn values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => numbers_equal(left, right),
        _ => left == right,
    }
}

/// Compare two JSON numbers without losing integer precision.
fn compare_numbers(
    left: &serde_json::Number,
    right: &serde_json::Number,
) -> Option<std::cmp::Ordering> {
    if let (Some(left), Some(right)) = (left.as_i64(), right.as_i64()) {
        return Some(left.cmp(&right));
    }
    if let (Some(left), Some(right)) = (left.as_u64(), right.as_u64()) {
        return Some(left.cmp(&right));
    }
    left.as_f64().partial_cmp(&right.as_f64())
}

/// Compare two JSON numbers without losing integer precision.
fn numbers_equal(left: &serde_json::Number, right: &serde_json::Number) -> bool {
    if let (Some(left), Some(right)) = (left.as_i64(), right.as_i64()) {
        return left == right;
    }
    if let (Some(left), Some(right)) = (left.as_u64(), right.as_u64()) {
        return left == right;
    }
    if let (Some(left), Some(right)) = (left.as_f64(), right.as_f64()) {
        return left == right;
    }
    left == right
}

/// Whether a JSON number is zero.
fn is_zero(number: &serde_json::Number) -> bool {
    number.as_f64() == Some(0.0)
}

/// Compute an integer result, keeping integers exact when the operator allows.
///
/// Division stays an integer only when it divides evenly. Overflow returns
/// `None`, so the caller can fall back to floating point instead of wrapping.
fn integer_arithmetic(left: i64, operator: ArithmeticOperator, right: i64) -> Option<i64> {
    match operator {
        ArithmeticOperator::Add => left.checked_add(right),
        ArithmeticOperator::Subtract => left.checked_sub(right),
        ArithmeticOperator::Multiply => left.checked_mul(right),
        ArithmeticOperator::Divide => {
            if right == 0 {
                None
            } else if left.checked_rem(right) == Some(0) {
                left.checked_div(right)
            } else {
                None
            }
        }
        ArithmeticOperator::Remainder => {
            if right == 0 {
                None
            } else if left == i64::MIN && right == -1 {
                Some(0)
            } else {
                left.checked_rem(right)
            }
        }
    }
}

/// Find the rows whose inline `for` loop clones the whole row.
fn find_special_rows(bound: &BoundTemplate) -> Vec<SpecialRow> {
    let mut rows: Vec<Option<SpecialRow>> = vec![None; bound.rows().len()];

    for content in bound.inline() {
        let Some(paragraph) = bound.paragraphs().get(content.paragraph) else {
            continue;
        };
        let Some(row_index) = paragraph.enclosing_row else {
            continue;
        };
        for node in &content.nodes {
            let AstNode::For(for_node) = node else {
                continue;
            };
            let Some(row) = bound.rows().get(row_index) else {
                continue;
            };
            let candidate = SpecialRow {
                row_index: row.path.last().copied().unwrap_or(0),
                table_path: row.table_path.clone(),
                text_span: row.text_start..row.text_end,
                item: for_node.item_name.clone(),
                iterable: for_node.iterable.clone(),
                driver: SpecialFor {
                    paragraph: content.paragraph,
                    span: for_node.span.start..for_node.span.end,
                    order: paragraph.text_start + for_node.span.start,
                },
            };
            let keep_existing = matches!(
                rows.get(row_index),
                Some(Some(existing)) if existing.driver.order <= candidate.driver.order
            );
            if !keep_existing && let Some(slot) = rows.get_mut(row_index) {
                *slot = Some(candidate);
            }
        }
    }

    rows.into_iter().flatten().collect()
}

fn is_special(paragraph: usize, for_node: &ForNode, special: Option<&SpecialFor>) -> bool {
    special.is_some_and(|special| {
        special.paragraph == paragraph
            && special.span.start == for_node.span.start
            && special.span.end == for_node.span.end
    })
}

fn full_span(block: &Block) -> Range<usize> {
    block.open.span.start..block.close.span.end
}

fn within(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn is_unit(node: &Node, unit: Unit) -> bool {
    node.as_element().is_some_and(|element| match unit {
        Unit::Blocks => element.role().is_block(),
        Unit::Rows => element.role() == Role::Row,
    })
}

/// The position of a physical child index in a container's logical unit list.
fn logical_index(container: &Element, unit: Unit, physical: usize) -> usize {
    container
        .children()
        .iter()
        .take(physical)
        .filter(|node| is_unit(node, unit))
        .count()
}

fn logical_range(container: &Element, unit: Unit, physical: &Range<usize>) -> Range<usize> {
    logical_index(container, unit, physical.start)..logical_index(container, unit, physical.end)
}

fn marker_logical(container: &Element, unit: Unit, physical: usize) -> Range<usize> {
    let start = logical_index(container, unit, physical);
    start..start + 1
}

/// Push the content range of a losing branch, so only the winning branch and
/// the tags that frame it survive.
fn push_content(
    ranges: &mut Vec<Range<usize>>,
    container: &Element,
    unit: Unit,
    physical: Range<usize>,
    wins: bool,
) {
    if !wins && physical.start < physical.end {
        ranges.push(logical_range(container, unit, &physical));
    }
}

/// Split a value on newlines, treating CRLF, CR and LF as one break.
fn split_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut segments = Vec::new();
    let mut start = 0;
    let mut index = 0;

    while index < bytes.len() {
        match bytes.get(index) {
            Some(&b'\r') => {
                if let Some(segment) = text.get(start..index) {
                    segments.push(segment);
                }
                index += 1;
                if bytes.get(index) == Some(&b'\n') {
                    index += 1;
                }
                start = index;
            }
            Some(&b'\n') => {
                if let Some(segment) = text.get(start..index) {
                    segments.push(segment);
                }
                index += 1;
                start = index;
            }
            Some(_) => index += 1,
            None => break,
        }
    }

    if let Some(segment) = text.get(start..) {
        segments.push(segment);
    }
    segments
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::*;
    use crate::domain::binding::bind;
    use crate::domain::document::{Document, TextNode};
    use crate::domain::plan::apply;
    use serde_json::json;

    fn element(name: &str, role: Role, children: Vec<Node>) -> Element {
        Element::new(
            name.to_owned(),
            role,
            format!("<{name}>").into_bytes(),
            format!("</{name}>").into_bytes(),
            false,
            children,
        )
    }

    fn text_node(value: &str) -> Node {
        Node::Text(TextNode::original(
            value.as_bytes().to_vec(),
            value.to_owned(),
        ))
    }

    fn run(value: &str) -> Node {
        Node::Element(element(
            "w:r",
            Role::Run,
            vec![Node::Element(element(
                "w:t",
                Role::Text,
                vec![text_node(value)],
            ))],
        ))
    }

    fn paragraph(value: &str) -> Node {
        Node::Element(element("w:p", Role::Paragraph, vec![run(value)]))
    }

    fn cell(paragraphs: Vec<Node>) -> Node {
        Node::Element(element("w:tc", Role::Cell, paragraphs))
    }

    fn row(cells: Vec<Node>) -> Node {
        Node::Element(element("w:tr", Role::Row, cells))
    }

    fn row_text(value: &str) -> Node {
        row(vec![cell(vec![paragraph(value)])])
    }

    fn table(rows: Vec<Node>) -> Node {
        Node::Element(element("w:tbl", Role::Table, rows))
    }

    fn document(children: Vec<Node>) -> Document {
        let body = element("w:body", Role::Body, children);
        let root = element("w:document", Role::Document, vec![Node::Element(body)]);
        Document::new(Vec::new(), root, Vec::new(), "w".to_owned())
    }

    fn evaluate_tree(
        children: Vec<Node>,
        context: Value,
        options: &TemplateOptions,
    ) -> Result<Element, RenderError> {
        let document = document(children);
        let bound = bind(&document, "word/document.xml").unwrap();
        let plan = evaluate(&document, &bound, &Context::from_json(context), options)?;
        Ok(apply(document.root(), &plan, document.word_prefix()).expect("apply"))
    }

    fn render(children: Vec<Node>, context: Value) -> Element {
        evaluate_tree(children, context, &TemplateOptions::default()).unwrap()
    }

    fn count_role(element: &Element, role: Role) -> usize {
        let mut count = usize::from(element.role() == role);
        for child in element.children() {
            if let Node::Element(child) = child {
                count += count_role(child, role);
            }
        }
        count
    }

    fn has_element(element: &Element, name: &str) -> bool {
        if element.name() == name {
            return true;
        }
        element
            .children()
            .iter()
            .filter_map(Node::as_element)
            .any(|child| has_element(child, name))
    }

    fn any_preserve_space(element: &Element) -> bool {
        for child in element.children() {
            match child {
                Node::Text(node) if node.preserve_space() => return true,
                Node::Element(child) if any_preserve_space(child) => return true,
                _ => {}
            }
        }
        false
    }

    #[test]
    fn ac1_variable_replaces_text() {
        let out = render(
            vec![paragraph("Hello {{user.name}}!")],
            json!({"user": {"name": "Ada"}}),
        );
        let text = out.text();
        assert_eq!(text, "Hello Ada!");
    }

    #[test]
    fn ac2_block_conditional_keeps_winning_branch() {
        let children = vec![
            paragraph("{% if admin %}"),
            paragraph("admin"),
            paragraph("{% endif %}"),
        ];
        let yes = render(children.clone(), json!({"admin": true}));
        assert_eq!(yes.text(), "admin");

        let no = render(children, json!({"admin": false}));
        assert_eq!(no.text(), "");
    }

    #[test]
    fn ac2_conditional_with_else_removes_losing_branch() {
        let children = vec![
            paragraph("{% if admin %}"),
            paragraph("yes"),
            paragraph("{% else %}"),
            paragraph("no"),
            paragraph("{% endif %}"),
        ];
        let yes = render(children.clone(), json!({"admin": true}));
        assert_eq!(yes.text(), "yes");

        let no = render(children, json!({"admin": false}));
        assert_eq!(no.text(), "no");
    }

    #[test]
    fn ac2_row_conditional_removes_rows() {
        let children = vec![table(vec![
            row_text("{% if admin %}"),
            row_text("yes"),
            row_text("{% endif %}"),
        ])];
        let yes = render(children.clone(), json!({"admin": true}));
        assert_eq!(count_role(&yes, Role::Row), 1);
        assert_eq!(yes.text(), "yes");

        let no = render(children, json!({"admin": false}));
        assert_eq!(count_role(&no, Role::Row), 1);
        assert_eq!(no.text(), "");
    }

    #[test]
    fn ac3_loop_repeats_body_once_per_item() {
        let children = vec![
            paragraph("{% for item in items %}"),
            paragraph("{{item.name}}"),
            paragraph("{% endfor %}"),
        ];
        let out = render(
            children,
            json!({"items": [{"name": "Pen"}, {"name": "Pad"}]}),
        );
        let text = out.text();
        assert_eq!(text, "PenPad");
    }

    #[test]
    fn ac3_row_loop_repeats_rows() {
        let children = vec![table(vec![
            row_text("{% for item in items %}"),
            row_text("{{item.name}}"),
            row_text("{% endfor %}"),
        ])];
        let out = render(
            children,
            json!({"items": [{"name": "Pen"}, {"name": "Pad"}]}),
        );
        assert_eq!(count_role(&out, Role::Row), 2);
        assert_eq!(out.text(), "PenPad");
    }

    #[test]
    fn ac4_nested_loops_produce_nested_plans() {
        let children = vec![
            paragraph("{% for order in orders %}"),
            paragraph("{{order.id}}"),
            paragraph("{% for item in order.items %}"),
            paragraph("{{item.name}}"),
            paragraph("{% endfor %}"),
            paragraph("{% endfor %}"),
        ];
        let out = render(
            children,
            json!({"orders": [
                {"id": "O1", "items": [{"name": "Pen"}, {"name": "Pad"}]},
                {"id": "O2", "items": [{"name": "Ruler"}]}
            ]}),
        );
        assert_eq!(out.text(), "O1PenPadO2Ruler");
    }

    #[test]
    fn ac4_loop_inside_a_cell_of_a_row_loop() {
        let children = vec![table(vec![
            row_text("{% for order in orders %}"),
            row(vec![
                cell(vec![paragraph("{{order.id}}")]),
                cell(vec![
                    paragraph("{% for item in order.items %}"),
                    paragraph("{{item.name}}"),
                    paragraph("{% endfor %}"),
                ]),
            ]),
            row_text("{% endfor %}"),
        ])];
        let out = render(
            children,
            json!({"orders": [
                {"id": "O1", "items": [{"name": "Pen"}, {"name": "Pad"}]},
                {"id": "O2", "items": [{"name": "Ruler"}]}
            ]}),
        );
        assert_eq!(out.text(), "O1PenPadO2Ruler");
    }

    #[test]
    fn ac5_missing_and_null_iterables_are_empty() {
        let children = vec![
            paragraph("{% for item in items %}"),
            paragraph("{{item.name}}"),
            paragraph("{% endfor %}"),
        ];
        let missing = render(children.clone(), json!({}));
        assert_eq!(missing.text(), "");

        let null = render(children, json!({"items": null}));
        assert_eq!(null.text(), "");
    }

    #[test]
    fn ac6_non_array_iterable_is_an_error() {
        let children = vec![
            paragraph("{% for item in items %}"),
            paragraph("{{item}}"),
            paragraph("{% endfor %}"),
        ];
        let error = evaluate_tree(
            children,
            json!({"items": "nope"}),
            &TemplateOptions::default(),
        )
        .unwrap_err();
        assert!(
            matches!(error, RenderError::ExpectedIterable { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn ac7_missing_value_policy_is_resolved() {
        let body = vec![paragraph("[{{missing}}]")];
        let error =
            evaluate_tree(body.clone(), json!({}), &TemplateOptions::default()).unwrap_err();
        assert!(matches!(error, RenderError::MissingValue { .. }));

        let empty = evaluate_tree(
            body.clone(),
            json!({}),
            &TemplateOptions::default().missing_value_policy(MissingValuePolicy::Empty),
        )
        .unwrap();
        assert_eq!(empty.text(), "[]");

        let kept = evaluate_tree(
            body,
            json!({}),
            &TemplateOptions::default().missing_value_policy(MissingValuePolicy::KeepPlaceholder),
        )
        .unwrap();
        assert_eq!(kept.text(), "[{{missing}}]");
    }

    #[test]
    fn ac7_line_break_policy_is_resolved_into_fragments() {
        let body = vec![paragraph("{{value}}")];
        let word_break = evaluate_tree(
            body.clone(),
            json!({"value": "a\nb"}),
            &TemplateOptions::default().line_break_policy(LineBreakPolicy::InsertWordBreak),
        )
        .unwrap();
        assert!(has_element(&word_break, "w:br"));
        assert_eq!(count_role(&word_break, Role::Paragraph), 1);

        let split = evaluate_tree(
            body,
            json!({"value": "a\nb"}),
            &TemplateOptions::default().line_break_policy(LineBreakPolicy::SplitParagraph),
        )
        .unwrap();
        assert_eq!(count_role(&split, Role::Paragraph), 2);
    }

    #[test]
    fn ac7_preserve_whitespace_is_resolved_into_the_plan() {
        let body = vec![paragraph("{{value}}")];
        let preserved = evaluate_tree(
            body.clone(),
            json!({"value": " padded "}),
            &TemplateOptions::default(),
        )
        .unwrap();
        assert!(any_preserve_space(&preserved));

        let not_preserved = evaluate_tree(
            body,
            json!({"value": " padded "}),
            &TemplateOptions::default().preserve_whitespace(false),
        )
        .unwrap();
        assert!(!any_preserve_space(&not_preserved));
    }

    #[test]
    fn ac8_loop_metadata_and_current_item_resolve() {
        let children = vec![
            paragraph("{% for tag in tags %}"),
            paragraph("{{@index}}:{{tag}}:{{@first}}:{{@last}}:{{.}}"),
            paragraph("{% endfor %}"),
        ];
        let out = render(children, json!({"tags": ["a", "b"]}));
        assert_eq!(out.text(), "0:a:true:false:a1:b:false:true:b");
    }

    #[test]
    fn ac8_metadata_outside_a_loop_is_an_error() {
        let error = evaluate_tree(
            vec![paragraph("{{@index}}")],
            json!({}),
            &TemplateOptions::default(),
        )
        .unwrap_err();
        assert!(
            matches!(error, RenderError::MetaOutsideLoop { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn ac8_current_item_outside_a_loop_is_an_error() {
        let error = evaluate_tree(
            vec![paragraph("{{.}}")],
            json!({"x": 1}),
            &TemplateOptions::default(),
        )
        .unwrap_err();
        assert!(
            matches!(error, RenderError::CurrentItemOutsideLoop),
            "{error:?}"
        );
    }

    #[test]
    fn ac9_primitive_array_elements_use_the_conversion_rules() {
        let children = vec![
            paragraph("{% for value in values %}"),
            paragraph("[{{.}}]"),
            paragraph("{% endfor %}"),
        ];
        let out = render(children, json!({"values": ["text", 42, 2.5, true]}));
        assert_eq!(out.text(), "[text][42][2.5][true]");
    }

    #[test]
    fn a_loop_variable_names_a_primitive_element() {
        let children = vec![
            paragraph("{% for tag in tags %}"),
            paragraph("{{tag}}|{{.}}"),
            paragraph("{% endfor %}"),
        ];
        let out = render(children, json!({"tags": ["a", "b"]}));
        assert_eq!(out.text(), "a|ab|b");
    }

    #[test]
    fn loop_metadata_works_inside_a_condition() {
        let children = vec![
            paragraph("{% for tag in tags %}"),
            paragraph(
                "{% if @first %}first:{% endif %}{{@index}}:{{tag}}{% if not @last %},{% endif %}",
            ),
            paragraph("{% endfor %}"),
        ];
        let out = render(children, json!({"tags": ["a", "b"]}));
        assert_eq!(out.text(), "first:0:a,1:b");
    }

    #[test]
    fn inline_conditional_replaces_the_whole_tag_span() {
        let body = vec![paragraph("a{% if x %}b{% else %}c{% endif %}d")];
        let yes = render(body.clone(), json!({"x": true}));
        assert_eq!(yes.text(), "abd");

        let no = render(body, json!({"x": false}));
        assert_eq!(no.text(), "acd");
    }

    #[test]
    fn inline_loop_in_one_row_clones_the_row() {
        let body = vec![table(vec![row_text(
            "{% for item in items %}{{item.name}}{% endfor %}",
        )])];
        let out = render(body, json!({"items": [{"name": "Pen"}, {"name": "Pad"}]}));
        assert_eq!(count_role(&out, Role::Row), 2);
        assert_eq!(out.text(), "PenPad");
    }

    #[test]
    fn inline_loop_metadata_works_inside_the_row_clone() {
        let body = vec![table(vec![row_text(
            "{% for item in items %}{{@index}}={{item}}{% endfor %}",
        )])];
        let out = render(body, json!({"items": ["a", "b"]}));
        assert_eq!(out.text(), "0=a1=b");
    }

    #[test]
    fn a_comment_is_removed() {
        let out = render(vec![paragraph("a{# gone #}b")], json!({}));
        assert_eq!(out.text(), "ab");
    }

    #[test]
    fn text_after_a_loop_renders_after_every_copy() {
        let children = vec![
            paragraph("{% for item in items %}"),
            paragraph("{{item}}"),
            paragraph("{% endfor %}"),
            paragraph("tail"),
        ];
        let out = render(children, json!({"items": ["a", "b"]}));
        assert_eq!(out.text(), "abtail");
    }

    #[test]
    fn a_second_loop_after_a_loop_renders() {
        let children = vec![
            paragraph("{% for item in first %}"),
            paragraph("{{item}}"),
            paragraph("{% endfor %}"),
            paragraph("{% for item in second %}"),
            paragraph("{{item}}"),
            paragraph("{% endfor %}"),
        ];
        let out = render(children, json!({"first": ["a"], "second": ["b"]}));
        assert_eq!(out.text(), "ab");
    }

    #[test]
    fn split_lines_handles_all_break_styles() {
        assert_eq!(split_lines("a\nb"), vec!["a", "b"]);
        assert_eq!(split_lines("a\r\nb"), vec!["a", "b"]);
        assert_eq!(split_lines("a\rb"), vec!["a", "b"]);
        assert_eq!(split_lines(""), vec![""]);
    }
}
