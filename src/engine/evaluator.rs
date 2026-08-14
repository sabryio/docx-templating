//! Template AST evaluation.
//!
//! Evaluates parsed template AST against context data to produce render plans.

use crate::context::Context;
use crate::engine::plan::{RenderPlan, TextReplacement};
use crate::engine::{
    conversion::value_to_string, path::resolve_path, truthiness::is_truthy, RenderError,
};
use crate::options::{MissingValuePolicy, TemplateOptions};
use crate::syntax::ast::{Expression, Node, Path};

/// Evaluate an AST to produce a render plan.
///
/// Walks the AST nodes and resolves variable placeholders against the context,
/// building a plan of text replacements.
///
/// Phase 6 handles Variable and If nodes. For blocks are still unsupported.
///
/// # Errors
///
/// Returns error if:
/// - A variable path cannot be resolved and policy is Error
/// - A value cannot be converted to string
/// - Unsupported node types (For) are encountered
pub fn evaluate_to_plan(
    ast: &[Node],
    context: &Context,
    options: &TemplateOptions,
    part_name: &str,
) -> crate::Result<RenderPlan> {
    let mut plan = RenderPlan::new(part_name.to_string());

    for node in ast {
        match node {
            Node::Text(_) => {
                // Text nodes don't need replacement
            }
            Node::Variable(var_node) => {
                let replacement = evaluate_variable(&var_node.expression, context, options)?;
                plan.add_replacement(TextReplacement::new(
                    var_node.span.start,
                    var_node.span.end,
                    replacement,
                ));
            }
            Node::If(if_node) => {
                evaluate_if_node(if_node, context, options, &mut plan)?;
            }
            Node::For(_) => {
                return Err(RenderError::UnsupportedBlockPlacement {
                    message: "loops not yet supported (Phase 7)".to_string(),
                }
                .into());
            }
            Node::Comment(_) => {
                // Comments are ignored during rendering
            }
        }
    }

    Ok(plan)
}

/// Evaluate a variable expression to a string.
fn evaluate_variable(
    expression: &Expression,
    context: &Context,
    options: &TemplateOptions,
) -> crate::Result<String> {
    let path = extract_path(expression)?;

    // Resolve the path in context
    let value = resolve_path(context.root(), path)?;

    match value {
        Some(v) => {
            // Convert value to string for document insertion
            value_to_string(v)
        }
        None => {
            // Apply missing value policy
            match options.missing_value_policy {
                MissingValuePolicy::Error => Err(RenderError::MissingValue {
                    path: format_path(path),
                }
                .into()),
                MissingValuePolicy::Empty => Ok(String::new()),
                MissingValuePolicy::KeepPlaceholder => {
                    // Reconstruct the placeholder syntax
                    Ok(format!("{{{{{}}}}}", format_path(path)))
                }
            }
        }
    }
}

/// Evaluate an if node and add appropriate operations to the plan.
fn evaluate_if_node(
    if_node: &crate::syntax::ast::IfNode,
    context: &Context,
    options: &TemplateOptions,
    plan: &mut RenderPlan,
) -> crate::Result<()> {
    // Evaluate the condition expression
    let condition_value = evaluate_condition(&if_node.condition, context)?;
    let is_condition_true = is_truthy(&condition_value);

    if is_condition_true {
        // Condition is true - process the then_branch content
        for node in &if_node.then_branch {
            evaluate_node_recursive(node, context, options, plan)?;
        }

        // Now remove everything EXCEPT the then_branch content:
        // - Remove from if_node.span.start to first_then_node.span.start (opening tag)
        // - If there's an else branch, remove from last_then_node.span.end to if_node.span.end (else branch + closing tag)
        // - If no else branch, remove from last_then_node.span.end to if_node.span.end (closing tag)

        if let (Some(first), Some(last)) = (if_node.then_branch.first(), if_node.then_branch.last())
        {
            // Remove opening tag: {% if ... %}
            plan.add_block_removal(if_node.span.start, first.span().start);

            // Remove everything after the then branch content
            plan.add_block_removal(last.span().end, if_node.span.end);
        }
    } else if let Some(else_branch) = &if_node.else_branch {
        // Condition is false but there's an else branch - process it
        for node in else_branch {
            evaluate_node_recursive(node, context, options, plan)?;
        }

        // Remove everything EXCEPT the else_branch content:
        // - Remove from if_node.span.start to first_else_node.span.start (if tag + then branch + else tag)
        // - Remove from last_else_node.span.end to if_node.span.end (closing endif tag)

        if let (Some(first), Some(last)) = (else_branch.first(), else_branch.last()) {
            // Remove everything before the else branch content
            plan.add_block_removal(if_node.span.start, first.span().start);

            // Remove closing tag: {% endif %}
            plan.add_block_removal(last.span().end, if_node.span.end);
        }
    } else {
        // Condition is false and no else branch - remove the entire block
        plan.add_block_removal(if_node.span.start, if_node.span.end);
    }

    Ok(())
}

/// Recursively evaluate a single node (for nested blocks).
fn evaluate_node_recursive(
    node: &Node,
    context: &Context,
    options: &TemplateOptions,
    plan: &mut RenderPlan,
) -> crate::Result<()> {
    match node {
        Node::Text(_) => {
            // Text nodes don't need replacement
            Ok(())
        }
        Node::Variable(var_node) => {
            let replacement = evaluate_variable(&var_node.expression, context, options)?;
            plan.add_replacement(TextReplacement::new(
                var_node.span.start,
                var_node.span.end,
                replacement,
            ));
            Ok(())
        }
        Node::If(if_node) => {
            // Recursively evaluate nested if blocks
            evaluate_if_node(if_node, context, options, plan)
        }
        Node::For(_) => Err(RenderError::UnsupportedBlockPlacement {
            message: "loops not yet supported (Phase 7)".to_string(),
        }
        .into()),
        Node::Comment(_) => {
            // Comments are ignored
            Ok(())
        }
    }
}

/// Evaluate a condition expression to a JSON value.
fn evaluate_condition(
    expression: &Expression,
    context: &Context,
) -> crate::Result<serde_json::Value> {
    match expression {
        Expression::Path(path) => {
            let value = resolve_path(context.root(), path)?;
            Ok(value.cloned().unwrap_or(serde_json::Value::Null))
        }
        Expression::Not(inner_expr) => {
            let inner_value = evaluate_condition(inner_expr, context)?;
            // Invert truthiness by evaluating and returning opposite boolean
            Ok(serde_json::Value::Bool(!is_truthy(&inner_value)))
        }
    }
}

/// Extract Path from an Expression (Phase 5: only handles Path expressions).
fn extract_path(expression: &Expression) -> crate::Result<&Path> {
    match expression {
        Expression::Path(path) => Ok(path),
        Expression::Not(_) => Err(RenderError::UnsupportedBlockPlacement {
            message: "'not' expressions not supported in variable context".to_string(),
        }
        .into()),
    }
}

/// Format a Path as a string for error messages.
fn format_path(path: &Path) -> String {
    use crate::syntax::ast::PathSegment;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::ast::PathSegment;
    use crate::syntax::Span;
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

    #[test]
    fn evaluate_simple_variable() {
        let ast = vec![make_var_node("name", 0, 8)];
        let ctx = Context::from_json(json!({"name": "Ada"}));
        let opts = TemplateOptions::default();

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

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

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements[0].replacement, "Grace");
    }

    #[test]
    fn missing_value_with_error_policy() {
        let ast = vec![make_var_node("missing", 0, 11)];
        let ctx = Context::from_json(json!({}));
        let opts = TemplateOptions::default(); // default is Error

        let result = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml");
        assert!(result.is_err());
    }

    #[test]
    fn missing_value_with_empty_policy() {
        let ast = vec![make_var_node("missing", 0, 11)];
        let ctx = Context::from_json(json!({}));
        let opts = TemplateOptions::default().missing_value_policy(MissingValuePolicy::Empty);

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements[0].replacement, "");
    }

    #[test]
    fn missing_value_with_keep_placeholder_policy() {
        let ast = vec![make_var_node("missing", 0, 11)];
        let ctx = Context::from_json(json!({}));
        let opts =
            TemplateOptions::default().missing_value_policy(MissingValuePolicy::KeepPlaceholder);

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        let replacements = plan.text_replacements();
        assert_eq!(replacements[0].replacement, "{{missing}}");
    }

    #[test]
    fn text_nodes_ignored() {
        let ast = vec![Node::Text(crate::syntax::ast::TextNode {
            text: "Hello".to_string(),
            span: Span::new("test", 0, 5),
        })];
        let ctx = Context::from_json(json!({}));
        let opts = TemplateOptions::default();

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        assert_eq!(plan.text_replacements().len(), 0);
    }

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

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        // Should evaluate the then branch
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

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        // Should add block removal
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

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        // Should evaluate then branch only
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

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        // Should evaluate else branch only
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

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        // not(false) = true, should include then branch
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

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        // Both conditions true, should evaluate innermost variable
        let replacements = plan.text_replacements();
        assert_eq!(replacements.len(), 1);
        assert_eq!(replacements[0].replacement, "VIP Content");
    }

    #[test]
    fn for_blocks_not_supported() {
        let ast = vec![Node::For(crate::syntax::ast::ForNode {
            item_name: "item".to_string(),
            iterable: Expression::Path(Path::field("items")),
            body: vec![],
            span: Span::new("test", 0, 10),
        })];
        let ctx = Context::from_json(json!({}));
        let opts = TemplateOptions::default();

        let result = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml");
        assert!(result.is_err());
    }
}
