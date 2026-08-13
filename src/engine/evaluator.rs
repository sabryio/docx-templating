//! Template AST evaluation.
//!
//! Evaluates parsed template AST against context data to produce render plans.

use crate::context::Context;
use crate::engine::plan::{RenderPlan, TextReplacement};
use crate::engine::{conversion::value_to_string, path::resolve_path, RenderError};
use crate::options::{MissingValuePolicy, TemplateOptions};
use crate::syntax::ast::{Expression, Node, Path};

/// Evaluate an AST to produce a render plan.
///
/// Walks the AST nodes and resolves variable placeholders against the context,
/// building a plan of text replacements.
///
/// Phase 5 only handles Variable nodes. If/For blocks return errors.
///
/// # Errors
///
/// Returns error if:
/// - A variable path cannot be resolved and policy is Error
/// - A value cannot be converted to string
/// - Unsupported node types (If, For) are encountered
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
            Node::If(_) => {
                return Err(RenderError::UnsupportedBlockPlacement {
                    message: "conditionals not yet supported (Phase 6)".to_string(),
                }
                .into());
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

        assert_eq!(plan.replacements.len(), 1);
        assert_eq!(plan.replacements[0].start, 0);
        assert_eq!(plan.replacements[0].end, 8);
        assert_eq!(plan.replacements[0].replacement, "Ada");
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

        assert_eq!(plan.replacements[0].replacement, "Grace");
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

        assert_eq!(plan.replacements[0].replacement, "");
    }

    #[test]
    fn missing_value_with_keep_placeholder_policy() {
        let ast = vec![make_var_node("missing", 0, 11)];
        let ctx = Context::from_json(json!({}));
        let opts =
            TemplateOptions::default().missing_value_policy(MissingValuePolicy::KeepPlaceholder);

        let plan = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml").unwrap();

        assert_eq!(plan.replacements[0].replacement, "{{missing}}");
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

        assert_eq!(plan.replacements.len(), 0);
    }

    #[test]
    fn if_blocks_not_supported() {
        let ast = vec![Node::If(crate::syntax::ast::IfNode {
            condition: Expression::Path(Path::field("active")),
            then_branch: vec![],
            else_branch: None,
            span: Span::new("test", 0, 10),
        })];
        let ctx = Context::from_json(json!({}));
        let opts = TemplateOptions::default();

        let result = evaluate_to_plan(&ast, &ctx, &opts, "word/document.xml");
        assert!(result.is_err());
    }
}
