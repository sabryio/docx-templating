//! winnow-based parser for template syntax.
//!
//! This module implements a single-pass parser using winnow combinators.
//! The parser converts template strings into AST nodes.

use winnow::{
    Parser,
    ascii::{alpha1, dec_uint, space0, space1},
    combinator::{alt, delimited, opt, preceded, repeat, separated, terminated},
    stream::{LocatingSlice, Location},
    token::{one_of, take_till, take_until, take_while},
};

use super::{SyntaxError, ast::*, span::Span};

/// Parse a complete template into a vector of nodes.
pub(crate) fn parse(input: &str) -> Result<Vec<Node>, SyntaxError> {
    let original_len = input.len();
    let mut located_input = LocatingSlice::new(input);

    match template_parser.parse_next(&mut located_input) {
        Ok(nodes) => Ok(nodes),
        Err(e) => {
            let span = Span::new("<input>", 0, original_len);
            Err(SyntaxError::ParseError {
                span,
                message: format!("{}", e),
            })
        }
    }
}

/// Parse a standalone expression, rejecting trailing input.
///
/// Used by the binding layer to read the condition of an `if` tag and the
/// iterable of a `for` tag without wrapping them in a variable placeholder.
pub(crate) fn parse_expression(input: &str) -> Result<Expression, SyntaxError> {
    let mut located_input = LocatingSlice::new(input);

    let expression = expression_parser
        .parse_next(&mut located_input)
        .map_err(|e| SyntaxError::ParseError {
            span: Span::new("<input>", 0, input.len()),
            message: format!("{}", e),
        })?;

    if located_input.current_token_start() != input.len() {
        return Err(SyntaxError::ParseError {
            span: Span::new("<input>", 0, input.len()),
            message: format!(
                "unexpected trailing input in expression at byte {}",
                located_input.current_token_start()
            ),
        });
    }

    Ok(expression)
}

/// Top-level parser that parses a sequence of nodes until end of input.
fn template_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Vec<Node>> {
    repeat(0.., node_parser).parse_next(input)
}

/// Parse a single node (text, variable, block, or comment).
fn node_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Node> {
    alt((
        comment_parser,
        variable_parser,
        block_if_parser,
        block_for_parser,
        text_parser,
    ))
    .parse_next(input)
}

/// Parse a comment: `{# ... #}`.
fn comment_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Node> {
    let start_pos = input.current_token_start();

    let text = delimited("{#", take_until(0.., "#}"), "#}").parse_next(input)?;

    let end_pos = input.current_token_start();

    Ok(Node::Comment(CommentNode {
        text: text.to_string(),
        span: Span::new("<input>", start_pos, end_pos),
    }))
}

/// Parse a variable placeholder: `{{expression}}`.
fn variable_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Node> {
    let start_pos = input.current_token_start();

    let expr =
        delimited("{{", delimited(space0, expression_parser, space0), "}}").parse_next(input)?;

    let end_pos = input.current_token_start();

    Ok(Node::Variable(VariableNode {
        expression: expr,
        span: Span::new("<input>", start_pos, end_pos),
    }))
}

/// Parse an expression (a path with optional filters, or `not expression`).
fn expression_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Expression> {
    alt((not_expression_parser, filtered_expression_parser)).parse_next(input)
}

/// Parse `not expression`.
fn not_expression_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Expression> {
    preceded(("not", space1), expression_parser)
        .map(|expr| Expression::Not(Box::new(expr)))
        .parse_next(input)
}

/// Parse a path followed by zero or more `| filter` calls.
fn filtered_expression_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Expression> {
    let value = path_expression_parser.parse_next(input)?;
    let filters: Vec<FilterCall> = repeat(
        0..,
        preceded(delimited(space0, '|', space0), filter_call_parser),
    )
    .parse_next(input)?;

    if filters.is_empty() {
        Ok(value)
    } else {
        Ok(Expression::Filter(FilterExpression {
            value: Box::new(value),
            filters,
        }))
    }
}

/// Parse one filter: `name` or `name: argument`.
fn filter_call_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<FilterCall> {
    let name = filter_name_parser.parse_next(input)?;
    let argument = opt(preceded(
        delimited(space0, ':', space0),
        filter_argument_parser,
    ))
    .parse_next(input)?;

    Ok(FilterCall { name, argument })
}

/// Parse a filter name: letters, digits and underscores, with no `@` prefix.
fn filter_name_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<String> {
    (
        alt((alpha1, "_")),
        take_while(0.., |c: char| c.is_alphanumeric() || c == '_'),
    )
        .take()
        .map(|s: &str| s.to_string())
        .parse_next(input)
}

/// Parse a filter argument as a quoted string or a bare token.
fn filter_argument_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<String> {
    alt((quoted_argument_parser, bare_argument_parser)).parse_next(input)
}

/// Parse a quoted argument. Both quote styles are accepted, and the text runs
/// to the matching quote.
fn quoted_argument_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<String> {
    let quote = one_of(('"', '\'')).parse_next(input)?;
    let text = take_while(0.., move |c: char| c != quote).parse_next(input)?;
    one_of(quote).parse_next(input)?;
    Ok(text.to_owned())
}

/// Parse an unquoted argument such as `2`, `de_DE` or `false`.
fn bare_argument_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<String> {
    take_while(1.., |c: char| {
        !c.is_whitespace() && !matches!(c, '|' | '}' | '%' | ':')
    })
    .map(|text: &str| text.to_owned())
    .parse_next(input)
}

/// Parse a path expression.
fn path_expression_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Expression> {
    path_parser.map(Expression::Path).parse_next(input)
}

/// Parse a path: `.`, `name`, `user.name`, `items.0`.
fn path_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Path> {
    // Handle current item: `.`
    // Use nth(1).map_or to safely handle the case where `.` is the only character
    // or is followed by a non-alphanumeric (e.g. `}}`, space, end of input).
    if input.starts_with('.')
        && !input
            .chars()
            .nth(1)
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    {
        ".".parse_next(input)?;
        return Ok(Path::current());
    }

    let segments = separated(1.., path_segment_parser, ".").parse_next(input)?;
    Ok(Path::new(segments))
}

/// Parse a single path segment: field name or numeric index.
fn path_segment_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<PathSegment> {
    alt((
        // dec_uint parses a decimal unsigned integer and fails cleanly on overflow —
        // no unwrap, no panic, no try_map boilerplate.
        dec_uint.map(PathSegment::Index),
        identifier_parser.map(PathSegment::Field),
    ))
    .parse_next(input)
}

/// Parse an identifier: an optional `@` prefix, then alphanumeric + underscore.
///
/// The `@` prefix marks loop metadata such as `@index`, `@first` and `@last`.
fn identifier_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<String> {
    (
        opt('@'),
        alt((alpha1, "_")),
        take_while(0.., |c: char| c.is_alphanumeric() || c == '_'),
    )
        .take()
        .map(|s: &str| s.to_string())
        .parse_next(input)
}

/// Parse an if block: `{% if expr %}...{% endif %}`.
fn block_if_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Node> {
    let start_pos = input.current_token_start();

    // Parse opening tag: {% if expr %}
    let condition = delimited(
        "{%",
        preceded(
            (space0, "if", space1),
            terminated(expression_parser, space0),
        ),
        "%}",
    )
    .parse_next(input)?;

    // Parse body until {% else %} or {% endif %}
    let mut then_branch = Vec::new();
    let mut else_branch = None;

    loop {
        let checkpoint = *input;

        // Try {% else %}
        if try_else_tag(input).is_ok() {
            // Parse else branch
            let mut else_nodes = Vec::new();
            loop {
                let checkpoint2 = *input;

                if try_endif_tag(input).is_ok() {
                    break;
                }

                *input = checkpoint2;

                let node = node_parser.parse_next(input)?;
                else_nodes.push(node);
            }

            else_branch = Some(else_nodes);
            break;
        }

        *input = checkpoint;

        // Try {% endif %}
        if try_endif_tag(input).is_ok() {
            break;
        }

        *input = checkpoint;

        // Parse node in then branch
        let node = node_parser.parse_next(input)?;
        then_branch.push(node);
    }

    let end_pos = input.current_token_start();

    Ok(Node::If(IfNode {
        condition,
        then_branch,
        else_branch,
        span: Span::new("<input>", start_pos, end_pos),
    }))
}

/// Parse a for loop: `{% for item in items %}...{% endfor %}`.
fn block_for_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Node> {
    let start_pos = input.current_token_start();

    // Parse opening tag: {% for item in items %}
    let (item_name, iterable) = delimited(
        "{%",
        preceded(
            (space0, "for", space1),
            terminated(
                (
                    terminated(identifier_parser, (space1, "in", space1)),
                    expression_parser,
                ),
                space0,
            ),
        ),
        "%}",
    )
    .parse_next(input)?;

    // Parse body until {% endfor %}
    let mut body = Vec::new();

    loop {
        let checkpoint = *input;

        if try_endfor_tag(input).is_ok() {
            break;
        }

        *input = checkpoint;

        let node = node_parser.parse_next(input)?;
        body.push(node);
    }

    let end_pos = input.current_token_start();

    Ok(Node::For(ForNode {
        item_name,
        iterable,
        body,
        span: Span::new("<input>", start_pos, end_pos),
    }))
}

/// Parse plain text (everything until next template syntax).
fn text_parser(input: &mut LocatingSlice<&str>) -> winnow::Result<Node> {
    let start_pos = input.current_token_start();

    let text = take_till(1.., |c| c == '{').parse_next(input)?;

    let end_pos = input.current_token_start();

    Ok(Node::Text(TextNode {
        text: text.to_string(),
        span: Span::new("<input>", start_pos, end_pos),
    }))
}

/// Helper: try to parse `{% else %}` tag.
fn try_else_tag(input: &mut LocatingSlice<&str>) -> winnow::Result<()> {
    delimited("{%", (space0, "else", space0), "%}")
        .void()
        .parse_next(input)
}

/// Helper: try to parse `{% endif %}` tag.
fn try_endif_tag(input: &mut LocatingSlice<&str>) -> winnow::Result<()> {
    delimited("{%", (space0, "endif", space0), "%}")
        .void()
        .parse_next(input)
}

/// Helper: try to parse `{% endfor %}` tag.
fn try_endfor_tag(input: &mut LocatingSlice<&str>) -> winnow::Result<()> {
    delimited("{%", (space0, "endfor", space0), "%}")
        .void()
        .parse_next(input)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn test_parse_plain_text() {
        let nodes = parse("Hello World").unwrap();
        assert_eq!(nodes.len(), 1);
        match &nodes[0] {
            Node::Text(t) => assert_eq!(t.text, "Hello World"),
            _ => panic!("Expected Text node"),
        }
    }

    #[test]
    fn test_parse_variable() {
        let nodes = parse("{{name}}").unwrap();
        assert_eq!(nodes.len(), 1);
        match &nodes[0] {
            Node::Variable(v) => match &v.expression {
                Expression::Path(p) => {
                    assert_eq!(p.segments.len(), 1);
                    assert_eq!(p.segments[0], PathSegment::Field("name".to_string()));
                }
                _ => panic!("Expected Path expression"),
            },
            _ => panic!("Expected Variable node"),
        }
    }

    #[test]
    fn test_parse_nested_path() {
        let nodes = parse("{{user.name}}").unwrap();
        match &nodes[0] {
            Node::Variable(v) => match &v.expression {
                Expression::Path(p) => {
                    assert_eq!(p.segments.len(), 2);
                    assert_eq!(p.segments[0], PathSegment::Field("user".to_string()));
                    assert_eq!(p.segments[1], PathSegment::Field("name".to_string()));
                }
                _ => panic!("Expected Path expression"),
            },
            _ => panic!("Expected Variable node"),
        }
    }

    #[test]
    fn test_parse_array_index() {
        let nodes = parse("{{items.0}}").unwrap();
        match &nodes[0] {
            Node::Variable(v) => match &v.expression {
                Expression::Path(p) => {
                    assert_eq!(p.segments.len(), 2);
                    assert_eq!(p.segments[0], PathSegment::Field("items".to_string()));
                    assert_eq!(p.segments[1], PathSegment::Index(0));
                }
                _ => panic!("Expected Path expression"),
            },
            _ => panic!("Expected Variable node"),
        }
    }

    #[test]
    fn test_parse_loop_metadata() {
        for name in ["@index", "@first", "@last"] {
            let source = format!("{{{{{name}}}}}");
            let nodes = parse(&source).unwrap();
            match &nodes[0] {
                Node::Variable(v) => match &v.expression {
                    Expression::Path(p) => {
                        assert_eq!(p.segments, vec![PathSegment::Field(name.to_string())]);
                    }
                    _ => panic!("Expected Path expression"),
                },
                _ => panic!("Expected Variable node"),
            }
        }
    }

    #[test]
    fn test_parse_not_expression() {
        let nodes = parse("{{not active}}").unwrap();
        match &nodes[0] {
            Node::Variable(v) => match &v.expression {
                Expression::Not(inner) => match &**inner {
                    Expression::Path(p) => {
                        assert_eq!(p.segments[0], PathSegment::Field("active".to_string()));
                    }
                    _ => panic!("Expected Path inside Not"),
                },
                _ => panic!("Expected Not expression"),
            },
            _ => panic!("Expected Variable node"),
        }
    }

    #[test]
    fn test_parse_filter() {
        let expression = parse_expression("name | upper").unwrap();
        match expression {
            Expression::Filter(filter) => {
                assert!(matches!(filter.value.as_ref(), Expression::Path(_)));
                assert_eq!(filter.filters.len(), 1);
                assert_eq!(filter.filters[0].name, "upper");
                assert!(filter.filters[0].argument.is_none());
            }
            other => panic!("Expected Filter expression, found {other:?}"),
        }
    }

    #[test]
    fn test_parse_filter_with_double_quoted_argument() {
        let expression = parse_expression("nickname | default: \"friend\"").unwrap();
        match expression {
            Expression::Filter(filter) => {
                assert_eq!(filter.filters[0].argument.as_deref(), Some("friend"));
            }
            other => panic!("Expected Filter expression, found {other:?}"),
        }
    }

    #[test]
    fn test_parse_filter_with_single_quoted_argument() {
        let expression = parse_expression("nickname | default: 'friend'").unwrap();
        match expression {
            Expression::Filter(filter) => {
                assert_eq!(filter.filters[0].argument.as_deref(), Some("friend"));
            }
            other => panic!("Expected Filter expression, found {other:?}"),
        }
    }

    #[test]
    fn test_parse_filter_with_bare_argument() {
        let expression = parse_expression("amount | round: 2").unwrap();
        match expression {
            Expression::Filter(filter) => {
                assert_eq!(filter.filters[0].argument.as_deref(), Some("2"));
            }
            other => panic!("Expected Filter expression, found {other:?}"),
        }
    }

    #[test]
    fn test_parse_filter_chain() {
        let expression = parse_expression("name | trim | upper").unwrap();
        match expression {
            Expression::Filter(filter) => {
                let names: Vec<&str> = filter
                    .filters
                    .iter()
                    .map(|call| call.name.as_str())
                    .collect();
                assert_eq!(names, ["trim", "upper"]);
            }
            other => panic!("Expected Filter expression, found {other:?}"),
        }
    }

    #[test]
    fn test_parse_filter_without_spaces() {
        let expression = parse_expression("name|upper").unwrap();
        assert!(matches!(expression, Expression::Filter(_)));
    }

    #[test]
    fn test_parse_filter_in_a_condition() {
        let nodes = parse("{% if name | len %}Yes{% endif %}").unwrap();
        match &nodes[0] {
            Node::If(if_node) => {
                assert!(matches!(if_node.condition, Expression::Filter(_)));
            }
            other => panic!("Expected If node, found {other:?}"),
        }
    }

    #[test]
    fn test_parse_filter_in_an_iterable() {
        let nodes = parse("{% for item in items | default: [] %}{{item}}{% endfor %}").unwrap();
        match &nodes[0] {
            Node::For(for_node) => {
                assert!(matches!(for_node.iterable, Expression::Filter(_)));
            }
            other => panic!("Expected For node, found {other:?}"),
        }
    }

    #[test]
    fn test_parse_filter_without_a_name_fails() {
        assert!(parse_expression("name |").is_err());
        assert!(parse_expression("name | : value").is_err());
    }

    #[test]
    fn test_parse_if_block() {
        let nodes = parse("{% if active %}Yes{% endif %}").unwrap();
        assert_eq!(nodes.len(), 1);
        match &nodes[0] {
            Node::If(if_node) => {
                assert_eq!(if_node.then_branch.len(), 1);
                assert!(if_node.else_branch.is_none());
            }
            _ => panic!("Expected If node"),
        }
    }

    #[test]
    fn test_parse_if_else_block() {
        let nodes = parse("{% if active %}Yes{% else %}No{% endif %}").unwrap();
        match &nodes[0] {
            Node::If(if_node) => {
                assert_eq!(if_node.then_branch.len(), 1);
                assert!(if_node.else_branch.is_some());
                assert_eq!(if_node.else_branch.as_ref().unwrap().len(), 1);
            }
            _ => panic!("Expected If node"),
        }
    }

    #[test]
    fn test_parse_for_loop() {
        let nodes = parse("{% for item in items %}{{item}}{% endfor %}").unwrap();
        assert_eq!(nodes.len(), 1);
        match &nodes[0] {
            Node::For(for_node) => {
                assert_eq!(for_node.item_name, "item");
                assert_eq!(for_node.body.len(), 1);
            }
            _ => panic!("Expected For node"),
        }
    }

    #[test]
    fn test_parse_comment() {
        let nodes = parse("{# this is a comment #}").unwrap();
        assert_eq!(nodes.len(), 1);
        match &nodes[0] {
            Node::Comment(c) => assert_eq!(c.text.trim(), "this is a comment"),
            _ => panic!("Expected Comment node"),
        }
    }

    #[test]
    fn test_parse_mixed_content() {
        let nodes = parse("Hello {{name}}!").unwrap();
        assert_eq!(nodes.len(), 3);
        match (&nodes[0], &nodes[1], &nodes[2]) {
            (Node::Text(t1), Node::Variable(_), Node::Text(t2)) => {
                assert_eq!(t1.text, "Hello ");
                assert_eq!(t2.text, "!");
            }
            _ => panic!("Expected Text, Variable, Text"),
        }
    }

    #[test]
    fn test_parse_current_item() {
        let nodes = parse("{{.}}").unwrap();
        match &nodes[0] {
            Node::Variable(v) => match &v.expression {
                Expression::Path(p) => {
                    assert_eq!(p.segments.len(), 1);
                    assert_eq!(p.segments[0], PathSegment::Current);
                }
                _ => panic!("Expected Path expression"),
            },
            _ => panic!("Expected Variable node"),
        }
    }

    // Snapshot tests for AST verification
    #[test]
    fn snapshot_plain_text() {
        let nodes = parse("Hello World").unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_single_variable() {
        let nodes = parse("{{name}}").unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_nested_path() {
        let nodes = parse("{{user.name}}").unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_array_access() {
        let nodes = parse("{{items.0.name}}").unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_not_expression() {
        let nodes = parse("{{not active}}").unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_if_block() {
        let nodes = parse("{% if active %}Content{% endif %}").unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_if_else_block() {
        let nodes = parse("{% if active %}Yes{% else %}No{% endif %}").unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_for_loop() {
        let nodes = parse("{% for item in items %}{{item}}{% endfor %}").unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_nested_blocks() {
        let nodes = parse(
            "{% for user in users %}{% if user.active %}{{user.name}}{% endif %}{% endfor %}",
        )
        .unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_complex_template() {
        let template = r#"Hello {{name}}!
{% if premium %}
Premium features:
{% for feature in features %}
  - {{feature.name}}: {{feature.description}}
{% endfor %}
{% else %}
Upgrade to premium!
{% endif %}"#;
        let nodes = parse(template).unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_comment() {
        let nodes = parse("{# This is a comment #}").unwrap();
        insta::assert_debug_snapshot!(nodes);
    }

    #[test]
    fn snapshot_current_item_in_loop() {
        let nodes = parse("{% for item in items %}{{.}}{% endfor %}").unwrap();
        insta::assert_debug_snapshot!(nodes);
    }
}
