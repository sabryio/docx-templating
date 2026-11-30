//! Abstract Syntax Tree node definitions for template syntax.
//!
//! This module defines the AST produced by parsing template strings.
//! All nodes are independent of DOCX/XML concerns.

use super::span::Span;

/// A node in the template AST.
///
/// Templates are parsed into a sequence of these nodes.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Node {
    /// Plain text (no template syntax).
    Text(TextNode),

    /// Variable placeholder: `{{expression}}`.
    Variable(VariableNode),

    /// Conditional block: `{% if expression %}...{% endif %}`.
    If(IfNode),

    /// Loop block: `{% for item in iterable %}...{% endfor %}`.
    For(ForNode),

    /// Comment: `{# comment text #}` (not rendered).
    Comment(CommentNode),
}

impl Node {
    /// Get the span of this node.
    pub fn span(&self) -> &Span {
        match self {
            Node::Text(n) => &n.span,
            Node::Variable(n) => &n.span,
            Node::If(n) => &n.span,
            Node::For(n) => &n.span,
            Node::Comment(n) => &n.span,
        }
    }
}

/// Plain text node.
#[derive(Debug, Clone, PartialEq)]
pub struct TextNode {
    /// The literal text content.
    pub text: String,

    /// Source location.
    pub span: Span,
}

/// Variable placeholder node: `{{expression}}`.
#[derive(Debug, Clone, PartialEq)]
pub struct VariableNode {
    /// The expression to evaluate.
    pub expression: Expression,

    /// Source location.
    pub span: Span,
}

/// Conditional block node: `{% if expression %}...{% endif %}`.
#[derive(Debug, Clone, PartialEq)]
pub struct IfNode {
    /// The condition expression.
    pub condition: Expression,

    /// Nodes to render if condition is truthy.
    pub then_branch: Vec<Node>,

    /// Optional `elif` branches, in source order.
    pub elif_branches: Vec<ElifBranch>,

    /// Optional else branch nodes.
    pub else_branch: Option<Vec<Node>>,

    /// Source location of the entire if block.
    pub span: Span,
}

/// One `elif` branch of a conditional.
#[derive(Debug, Clone, PartialEq)]
pub struct ElifBranch {
    /// The branch condition.
    pub condition: Expression,

    /// Nodes to render when the condition is truthy.
    pub body: Vec<Node>,
}

/// Loop block node: `{% for item in iterable %}...{% endfor %}`.
#[derive(Debug, Clone, PartialEq)]
pub struct ForNode {
    /// The loop variable name.
    pub item_name: String,

    /// The expression to iterate over.
    pub iterable: Expression,

    /// Nodes to render for each iteration.
    pub body: Vec<Node>,

    /// Source location of the entire for block.
    pub span: Span,
}

/// Comment node: `{# comment #}`.
#[derive(Debug, Clone, PartialEq)]
pub struct CommentNode {
    /// The comment text (not rendered).
    pub text: String,

    /// Source location.
    pub span: Span,
}

/// An expression that can be evaluated against a context.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Expression {
    /// A path expression: `name`, `user.name`, `items.0`.
    Path(Path),

    /// A literal value: `"open"`, `42`, `true`, `null`.
    Literal(Literal),

    /// Logical negation: `not expression`.
    Not(Box<Expression>),

    /// A path with one or more filters: `name | upper`, `price | format: "0.00"`.
    Filter(FilterExpression),

    /// A comparison: `total > 100`, `status == "open"`.
    Comparison(ComparisonExpression),

    /// A logical combination: `active and verified`, `draft or revised`.
    Logical(LogicalExpression),

    /// An arithmetic operation: `price * quantity`, `subtotal + tax`.
    Arithmetic(ArithmeticExpression),

    /// Arithmetic negation: `-value`.
    Negate(Box<Expression>),
}

/// A literal value written in a template expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    /// A quoted string, already unescaped: `"open"` or `'open'`.
    String(String),

    /// A number in its source spelling: `42`, `-1`, `2.5`, `1e3`.
    ///
    /// The spelling is kept so the evaluator can preserve integers exactly.
    Number(String),

    /// `true` or `false`.
    Bool(bool),

    /// `null`.
    Null,
}

/// A comparison between two value expressions.
#[derive(Debug, Clone, PartialEq)]
pub struct ComparisonExpression {
    /// The left operand.
    pub left: Box<Expression>,

    /// The comparison operator.
    pub operator: ComparisonOperator,

    /// The right operand.
    pub right: Box<Expression>,
}

/// A comparison operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComparisonOperator {
    /// `==`
    Equal,

    /// `!=`
    NotEqual,

    /// `<`
    Less,

    /// `<=`
    LessEqual,

    /// `>`
    Greater,

    /// `>=`
    GreaterEqual,
}

impl ComparisonOperator {
    /// The operator as it is written in a template.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ComparisonOperator::Equal => "==",
            ComparisonOperator::NotEqual => "!=",
            ComparisonOperator::Less => "<",
            ComparisonOperator::LessEqual => "<=",
            ComparisonOperator::Greater => ">",
            ComparisonOperator::GreaterEqual => ">=",
        }
    }
}

/// A logical combination of two expressions.
#[derive(Debug, Clone, PartialEq)]
pub struct LogicalExpression {
    /// The left operand.
    pub left: Box<Expression>,

    /// The logical operator.
    pub operator: LogicalOperator,

    /// The right operand.
    pub right: Box<Expression>,
}

/// A logical operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogicalOperator {
    /// `and`
    And,

    /// `or`
    Or,
}

/// An arithmetic operation between two value expressions.
#[derive(Debug, Clone, PartialEq)]
pub struct ArithmeticExpression {
    /// The left operand.
    pub left: Box<Expression>,

    /// The arithmetic operator.
    pub operator: ArithmeticOperator,

    /// The right operand.
    pub right: Box<Expression>,
}

/// An arithmetic operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArithmeticOperator {
    /// `+`
    Add,

    /// `-`
    Subtract,

    /// `*`
    Multiply,

    /// `/`
    Divide,

    /// `%`
    Remainder,
}

impl ArithmeticOperator {
    /// The operator as it is written in a template.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ArithmeticOperator::Add => "+",
            ArithmeticOperator::Subtract => "-",
            ArithmeticOperator::Multiply => "*",
            ArithmeticOperator::Divide => "/",
            ArithmeticOperator::Remainder => "%",
        }
    }
}

/// A value expression with a chain of filters.
///
/// Filters apply left to right, each receiving the result of the one before it.
#[derive(Debug, Clone, PartialEq)]
pub struct FilterExpression {
    /// The value the first filter receives.
    pub value: Box<Expression>,

    /// The filters to apply, in source order.
    pub filters: Vec<FilterCall>,
}

/// One filter in a chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterCall {
    /// The filter name, such as `upper` or `default`.
    pub name: String,

    /// The optional argument written after a colon, already unquoted.
    ///
    /// For `{{name | default: "friend"}}` this is `Some("friend")`.
    pub argument: Option<String>,
}

/// A path expression for accessing data in the context.
///
/// Examples:
/// - `name` → `[Field("name")]`
/// - `user.name` → `[Field("user"), Field("name")]`
/// - `items.0` → `[Field("items"), Index(0)]`
/// - `.` → `[Current]`
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    /// The segments that make up this path.
    pub segments: Vec<PathSegment>,
}

impl Path {
    /// Creates a new path from segments.
    pub fn new(segments: Vec<PathSegment>) -> Self {
        Self { segments }
    }

    /// Creates a path for the current item (`.`).
    pub fn current() -> Self {
        Self {
            segments: vec![PathSegment::Current],
        }
    }

    /// Creates a simple field path.
    #[cfg(test)]
    pub fn field(name: impl Into<String>) -> Self {
        Self {
            segments: vec![PathSegment::Field(name.into())],
        }
    }
}

/// A single segment in a path expression.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PathSegment {
    /// A field access: `.name`.
    Field(String),

    /// An array index: `.0`.
    Index(usize),

    /// The current item: `.` (in loops).
    Current,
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

    #[test]
    fn test_path_current() {
        let path = Path::current();
        assert_eq!(path.segments, vec![PathSegment::Current]);
    }

    #[test]
    fn test_path_field() {
        let path = Path::field("name");
        assert_eq!(path.segments, vec![PathSegment::Field("name".to_string())]);
    }

    #[test]
    fn test_path_new() {
        let path = Path::new(vec![
            PathSegment::Field("user".to_string()),
            PathSegment::Field("name".to_string()),
        ]);
        assert_eq!(path.segments.len(), 2);
    }

    #[test]
    fn test_expression_not() {
        let expr = Expression::Not(Box::new(Expression::Path(Path::field("active"))));
        match expr {
            Expression::Not(inner) => match *inner {
                Expression::Path(_) => {}
                _ => panic!("Expected Path inside Not"),
            },
            _ => panic!("Expected Not expression"),
        }
    }

    #[test]
    fn test_expression_filter() {
        let expr = Expression::Filter(FilterExpression {
            value: Box::new(Expression::Path(Path::field("name"))),
            filters: vec![
                FilterCall {
                    name: "trim".to_owned(),
                    argument: None,
                },
                FilterCall {
                    name: "default".to_owned(),
                    argument: Some("friend".to_owned()),
                },
            ],
        });

        match expr {
            Expression::Filter(filter) => {
                assert_eq!(filter.filters.len(), 2);
                assert_eq!(filter.filters[1].name, "default");
                assert_eq!(filter.filters[1].argument.as_deref(), Some("friend"));
            }
            _ => panic!("Expected Filter expression"),
        }
    }
}
