//! Template binding.
//!
//! Binding connects the parsed template syntax to the document tree. It builds
//! a document order map from paragraphs and rows to character ranges, finds the
//! structural block tags that sit in their own paragraph or row, matches them
//! into a block tree, and parses the remaining paragraphs as inline content.
//!
//! Every placement mistake is rejected here, at load time, with a typed error,
//! so the evaluator and the renderer never have to guess.

// The binding is consumed by the evaluator in a later ticket.
#![allow(dead_code)]

use std::ops::Range;

use crate::domain::document::projection::{Projection, ProjectionError, ResolvedSlice, project};
use crate::domain::document::{Document, Element, Node, Role};
use crate::syntax::ast::{Expression, Node as AstNode};
use crate::syntax::parse_expression;

/// A byte range in the concatenated template text.
pub(crate) type TextSpan = Range<usize>;

/// A bound paragraph and its place in the concatenated text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoundParagraph {
    /// Child indices from the root element to the paragraph.
    pub(crate) path: Vec<usize>,
    /// Start offset in the concatenated text.
    pub(crate) text_start: usize,
    /// End offset in the concatenated text.
    pub(crate) text_end: usize,
    /// The nearest enclosing table row, if any.
    pub(crate) enclosing_row: Option<usize>,
    /// The paragraph projection, used to resolve spans to text nodes.
    pub(crate) projection: Projection,
}

impl BoundParagraph {
    /// The paragraph text.
    pub(crate) fn text(&self) -> &str {
        self.projection.text()
    }
}

/// A bound table row and its place in the concatenated text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoundRow {
    /// Child indices from the root element to the row.
    pub(crate) path: Vec<usize>,
    /// Child indices from the root element to the table that owns the row.
    pub(crate) table_path: Vec<usize>,
    /// Start offset in the concatenated text.
    pub(crate) text_start: usize,
    /// End offset in the concatenated text.
    pub(crate) text_end: usize,
    /// Index of the first bound paragraph in the row.
    pub(crate) first_paragraph: usize,
}

/// The container a block lives in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Sibling blocks inside a body, cell or block container.
    Blocks(Vec<usize>),
    /// Sibling rows inside a table.
    Rows(Vec<usize>),
}

/// A tag found while binding.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tag {
    /// `{% if expression %}`
    IfStart(Expression),
    /// `{% elif expression %}`
    Elif(Expression),
    /// `{% else %}`
    Else,
    /// `{% endif %}`
    IfEnd,
    /// `{% for item in iterable %}`
    ForStart {
        /// The loop variable name.
        item: String,
        /// The expression to iterate over.
        iterable: Expression,
    },
    /// `{% endfor %}`
    ForEnd,
}

impl Tag {
    /// The tag name used in error messages.
    fn name(&self) -> &'static str {
        match self {
            Tag::IfStart(_) => "{% if %}",
            Tag::Elif(_) => "{% elif %}",
            Tag::Else => "{% else %}",
            Tag::IfEnd => "{% endif %}",
            Tag::ForStart { .. } => "{% for %}",
            Tag::ForEnd => "{% endfor %}",
        }
    }

    /// Whether this tag opens a block.
    fn is_open(&self) -> bool {
        matches!(self, Tag::IfStart(_) | Tag::ForStart { .. })
    }

    /// Whether this tag closes a block.
    fn is_close(&self) -> bool {
        matches!(self, Tag::IfEnd | Tag::ForEnd)
    }

    /// Whether this closing tag belongs to the given opening tag.
    fn closes(&self, open: &Tag) -> bool {
        matches!(
            (open, self),
            (Tag::IfStart(_), Tag::IfEnd) | (Tag::ForStart { .. }, Tag::ForEnd)
        )
    }
}

/// A tag placed in the tree.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TagSite {
    /// Index into [`BoundTemplate::paragraphs`].
    pub(crate) paragraph: usize,
    /// Child indices from the root element to the paragraph.
    pub(crate) path: Vec<usize>,
    /// The sibling index of the marker paragraph or row.
    pub(crate) index: usize,
    /// The container the block lives in.
    pub(crate) scope: Scope,
    /// The tag text range in the concatenated text.
    pub(crate) span: TextSpan,
    /// The parsed tag.
    pub(crate) tag: Tag,
}

/// The shape of a bound block.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BlockKind {
    /// A conditional with a then branch, optional `elif` branches and an
    /// optional else branch.
    Conditional {
        /// The condition.
        condition: Expression,
        /// The `elif` conditions, in source order.
        elifs: Vec<Expression>,
        /// Whether an `{% else %}` tag is present.
        has_else: bool,
    },
    /// A loop over an iterable.
    Loop {
        /// The loop variable name.
        item: String,
        /// The iterable expression.
        iterable: Expression,
    },
}

/// A block resolved at bind time.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    /// The block shape.
    pub(crate) kind: BlockKind,
    /// The container the block lives in.
    pub(crate) scope: Scope,
    /// The opening tag.
    pub(crate) open: TagSite,
    /// The closing tag.
    pub(crate) close: TagSite,
    /// The `{% elif %}` tags, in source order.
    pub(crate) elif_sites: Vec<TagSite>,
    /// The `{% else %}` tag, when present.
    pub(crate) else_site: Option<TagSite>,
    /// Sibling indices of the then branch inside the scope.
    pub(crate) then_body: Range<usize>,
    /// Sibling indices of the else branch inside the scope.
    pub(crate) else_body: Option<Range<usize>>,
    /// Blocks nested directly in this block.
    pub(crate) children: Vec<Block>,
}

impl Block {
    /// A short name used in error messages.
    pub(crate) fn name(&self) -> &'static str {
        match self.kind {
            BlockKind::Conditional { .. } => "{% if %}",
            BlockKind::Loop { .. } => "{% for %}",
        }
    }
}

/// The inline content of a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InlineContent {
    /// Index into [`BoundTemplate::paragraphs`].
    pub(crate) paragraph: usize,
    /// The parsed nodes. Spans are relative to the paragraph text.
    pub(crate) nodes: Vec<AstNode>,
}

/// A template bound to a document tree.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BoundTemplate {
    part: String,
    text: String,
    paragraphs: Vec<BoundParagraph>,
    rows: Vec<BoundRow>,
    blocks: Vec<Block>,
    inline: Vec<InlineContent>,
}

/// An error raised while binding.
///
/// Every variant names the part and the block it came from, so a caller can
/// match the cause without parsing the message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BindingError {
    /// The template syntax could not be parsed.
    #[error("template syntax error in {part}: {message}")]
    Syntax {
        /// The part name.
        part: String,
        /// The parser message.
        message: String,
    },

    /// A template delimiter was found inside an element the model does not type.
    #[error("template delimiter inside opaque element {element} in {part} at byte {offset}")]
    TemplateInOpaqueElement {
        /// The part name.
        part: String,
        /// The qualified element name.
        element: String,
        /// Offset of the delimiter within the opaque text.
        offset: usize,
    },

    /// A structural tag shares its paragraph with other text.
    #[error("a {container} tag in {part} shares its container with other text at {span:?}")]
    TagSharesContainer {
        /// The part name.
        part: String,
        /// The kind of container, such as `paragraph`.
        container: &'static str,
        /// The tag text range.
        span: TextSpan,
    },

    /// A block opens in one container and closes in another.
    #[error("block in {part} opens in {open:?} and closes in {close:?}")]
    BodyCrossesContainer {
        /// The part name.
        part: String,
        /// The opening container path.
        open: Vec<usize>,
        /// The closing container path.
        close: Vec<usize>,
    },

    /// A loop body wraps a whole table.
    #[error("loop in {part} wraps a whole table at {span:?}; loop over a table row instead")]
    LoopWrapsTable {
        /// The part name.
        part: String,
        /// The opening tag range.
        span: TextSpan,
    },

    /// An inline loop appears outside a table row.
    #[error("inline loop in {part} at paragraph {path:?} is outside a table row")]
    UnsupportedInlineLoop {
        /// The part name.
        part: String,
        /// The paragraph path.
        path: Vec<usize>,
    },

    /// A paragraph holds two structural tags.
    #[error("two structural tags in one block in {part} at {first:?} and {second:?}")]
    MultipleTagsInBlock {
        /// The part name.
        part: String,
        /// The block path.
        path: Vec<usize>,
        /// The first tag range.
        first: TextSpan,
        /// The second tag range.
        second: TextSpan,
    },

    /// A block was opened and never closed.
    #[error("unclosed block in {part} at {span:?}")]
    UnclosedBlock {
        /// The part name.
        part: String,
        /// The opening tag range.
        span: TextSpan,
    },

    /// A closing tag has no opening tag.
    #[error("unexpected tag in {part} at {span:?}")]
    UnexpectedTag {
        /// The part name.
        part: String,
        /// The tag range.
        span: TextSpan,
    },

    /// A closing tag does not match the open block.
    #[error("mismatched block in {part}: opened at {open:?} but closed at {close:?}")]
    MismatchedBlock {
        /// The part name.
        part: String,
        /// The opening tag range.
        open: TextSpan,
        /// The closing tag range.
        close: TextSpan,
    },
}

impl BindingError {
    /// The part the error refers to.
    pub(crate) fn part(&self) -> &str {
        match self {
            BindingError::Syntax { part, .. }
            | BindingError::TemplateInOpaqueElement { part, .. }
            | BindingError::TagSharesContainer { part, .. }
            | BindingError::BodyCrossesContainer { part, .. }
            | BindingError::LoopWrapsTable { part, .. }
            | BindingError::UnsupportedInlineLoop { part, .. }
            | BindingError::MultipleTagsInBlock { part, .. }
            | BindingError::UnclosedBlock { part, .. }
            | BindingError::UnexpectedTag { part, .. }
            | BindingError::MismatchedBlock { part, .. } => part,
        }
    }
}

impl BoundTemplate {
    /// The part name.
    pub(crate) fn part(&self) -> &str {
        &self.part
    }

    /// The concatenated text that was parsed.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// The bound paragraphs in document order.
    pub(crate) fn paragraphs(&self) -> &[BoundParagraph] {
        &self.paragraphs
    }

    /// The bound rows in document order.
    pub(crate) fn rows(&self) -> &[BoundRow] {
        &self.rows
    }

    /// The top level blocks in document order.
    pub(crate) fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// The inline content of the paragraphs that hold no structural tag.
    pub(crate) fn inline(&self) -> &[InlineContent] {
        &self.inline
    }

    /// The paragraph that contains the given text offset.
    pub(crate) fn paragraph_at(&self, offset: usize) -> Option<usize> {
        self.paragraphs
            .iter()
            .position(|paragraph| contains(paragraph.text_start, paragraph.text_end, offset))
    }

    /// The row that contains the given text offset.
    pub(crate) fn row_at(&self, offset: usize) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| contains(row.text_start, row.text_end, offset))
    }

    /// Paragraphs fully covered by the half open range `[start, end)`.
    ///
    /// An empty paragraph is covered when its position falls inside the range.
    pub(crate) fn paragraphs_in_range(&self, range: TextSpan) -> Vec<usize> {
        self.paragraphs
            .iter()
            .enumerate()
            .filter(|(_, paragraph)| covered(paragraph.text_start, paragraph.text_end, &range))
            .map(|(index, _)| index)
            .collect()
    }

    /// Rows fully covered by the half open range `[start, end)`.
    pub(crate) fn rows_in_range(&self, range: TextSpan) -> Vec<usize> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| covered(row.text_start, row.text_end, &range))
            .map(|(index, _)| index)
            .collect()
    }

    /// Whether a span starts and ends inside the same paragraph.
    pub(crate) fn is_inline(&self, span: &TextSpan) -> bool {
        match (
            self.paragraph_at(span.start),
            self.paragraph_at(span.end.saturating_sub(1)),
        ) {
            (Some(left), Some(right)) => left == right,
            _ => false,
        }
    }

    /// Resolve a range of a paragraph to the text nodes it covers.
    ///
    /// `span` is relative to the paragraph text.
    pub(crate) fn resolve_inline(
        &self,
        paragraph: usize,
        span: &TextSpan,
    ) -> Result<Vec<ResolvedSlice>, ProjectionError> {
        match self.paragraphs.get(paragraph) {
            Some(paragraph) => paragraph.projection.resolve(span.start, span.end),
            None => Ok(Vec::new()),
        }
    }
}

/// Bind the template syntax in a document tree.
pub(crate) fn bind(document: &Document, part: &str) -> Result<BoundTemplate, BindingError> {
    let mut collector = Collector::new(part);
    let mut path = Vec::new();
    collector.walk(document.root(), &mut path, None);

    if let Some(error) = collector.error {
        return Err(error);
    }

    let Collector {
        paragraphs,
        rows,
        text,
        containers,
        ..
    } = collector;

    let sites = marker_sites(&paragraphs, &rows, &text, part)?;
    let blocks = match_blocks(&sites, &containers, part)?;
    let inline = collect_inline(&paragraphs, &rows, &sites, part)?;

    Ok(BoundTemplate {
        part: part.to_owned(),
        text,
        paragraphs,
        rows,
        blocks,
        inline,
    })
}

/// The concatenated text of a part and one range per paragraph.
///
/// Diagnostics use this to turn a span from a [`BindingError`] into a line, and
/// it walks the tree exactly as [`bind`] does, so the offsets always line up.
pub(crate) fn text_view(document: &Document, part: &str) -> (String, Vec<Range<usize>>) {
    let mut collector = Collector::new(part);
    collector.walk(document.root(), &mut Vec::new(), None);
    let ranges = collector
        .paragraphs
        .iter()
        .map(|paragraph| paragraph.text_start..paragraph.text_end)
        .collect();
    (collector.text, ranges)
}

/// What a paragraph turned out to be.
enum ParagraphClass {
    /// A structural tag that must be matched with its pair.
    Tag(Tag),
    /// Inline content.
    Inline(Vec<AstNode>),
    /// Whitespace only.
    Empty,
}

fn classify_paragraph(
    text: &str,
    path: &[usize],
    text_start: usize,
    part: &str,
) -> Result<ParagraphClass, BindingError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(ParagraphClass::Empty);
    }

    let lead = text.len() - text.trim_start().len();
    let tags = scan_tags(trimmed).map_err(|offset| BindingError::Syntax {
        part: part.to_owned(),
        message: format!("unclosed block tag at byte {}", text_start + lead + offset),
    })?;

    if let Some(tag_range) = tags.first()
        && tags.len() == 1
        && tag_range.start == 0
        && tag_range.end == trimmed.len()
    {
        let tag = parse_tag(tag_range, trimmed, text_start + lead, part)?;
        return Ok(ParagraphClass::Tag(tag));
    }

    match parse_covered(text) {
        Ok(nodes) => Ok(ParagraphClass::Inline(nodes)),
        Err(message) => {
            let absolute: Vec<TextSpan> = tags
                .iter()
                .map(|tag| text_start + lead + tag.start..text_start + lead + tag.end)
                .collect();
            match absolute.as_slice() {
                [] => Err(BindingError::Syntax {
                    part: part.to_owned(),
                    message: format!("in paragraph {path:?}: {message}"),
                }),
                [first] => {
                    // A single structural tag with other text around it. If the
                    // tag itself is unknown the parser message is the real cause.
                    if let Some(tag_range) = tags.first() {
                        parse_tag(tag_range, trimmed, text_start + lead, part)?;
                    }
                    Err(BindingError::TagSharesContainer {
                        part: part.to_owned(),
                        container: "paragraph",
                        span: first.clone(),
                    })
                }
                [first, second, ..] => Err(BindingError::MultipleTagsInBlock {
                    part: part.to_owned(),
                    path: path.to_vec(),
                    first: first.clone(),
                    second: second.clone(),
                }),
            }
        }
    }
}

/// Collect the marker sites for paragraphs and rows in document order.
fn marker_sites(
    paragraphs: &[BoundParagraph],
    rows: &[BoundRow],
    text: &str,
    part: &str,
) -> Result<Vec<TagSite>, BindingError> {
    // A row is a marker row when its whole text is one block tag.
    let mut row_tags: Vec<Option<(Tag, TextSpan, usize)>> = vec![None; rows.len()];
    for (index, row) in rows.iter().enumerate() {
        let Some(row_text) = text.get(row.text_start..row.text_end) else {
            continue;
        };
        let trimmed = row_text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lead = row_text.len() - row_text.trim_start().len();
        let tags = scan_tags(trimmed).map_err(|offset| BindingError::Syntax {
            part: part.to_owned(),
            message: format!(
                "unclosed block tag at byte {}",
                row.text_start + lead + offset
            ),
        })?;
        let Some(tag_range) = tags.first() else {
            continue;
        };
        if tags.len() != 1 || tag_range.start != 0 || tag_range.end != trimmed.len() {
            continue;
        }
        let start = row.text_start + lead;
        let tag = parse_tag(tag_range, trimmed, start, part)?;
        let span = start..start + trimmed.len();
        let paragraph = paragraphs
            .iter()
            .position(|paragraph| paragraph.text_start <= start && start < paragraph.text_end)
            .or_else(|| {
                paragraphs
                    .iter()
                    .position(|paragraph| paragraph.text_start == start)
            })
            .ok_or_else(|| BindingError::Syntax {
                part: part.to_owned(),
                message: format!("marker row at byte {start} has no paragraph"),
            })?;
        if let Some(slot) = row_tags.get_mut(index) {
            *slot = Some((tag, span, paragraph));
        }
    }

    let mut emitted_rows = vec![false; rows.len()];
    let mut sites = Vec::new();

    for (index, paragraph) in paragraphs.iter().enumerate() {
        if let Some(row_index) = paragraph.enclosing_row
            && let Some((tag, span, marker_paragraph)) =
                row_tags.get(row_index).and_then(Option::as_ref)
        {
            let emitted = emitted_rows.get(row_index).copied().unwrap_or(true);
            let Some(row) = rows.get(row_index) else {
                continue;
            };
            if *marker_paragraph == index && !emitted {
                if let Some(flag) = emitted_rows.get_mut(row_index) {
                    *flag = true;
                }
                sites.push(TagSite {
                    paragraph: index,
                    path: row.path.clone(),
                    index: sibling_index(&row.path),
                    scope: Scope::Rows(row.table_path.clone()),
                    span: span.clone(),
                    tag: tag.clone(),
                });
            }
            continue;
        }

        match classify_paragraph(
            paragraph.text(),
            &paragraph.path,
            paragraph.text_start,
            part,
        )? {
            ParagraphClass::Tag(tag) => sites.push(TagSite {
                paragraph: index,
                path: paragraph.path.clone(),
                index: sibling_index(&paragraph.path),
                scope: Scope::Blocks(parent(&paragraph.path)),
                span: paragraph.text_start..paragraph.text_end,
                tag,
            }),
            ParagraphClass::Inline(_) | ParagraphClass::Empty => {}
        }
    }

    Ok(sites)
}

/// Match the marker sites into a block tree.
fn match_blocks(
    sites: &[TagSite],
    containers: &[ContainerInfo],
    part: &str,
) -> Result<Vec<Block>, BindingError> {
    struct Open {
        tag: Tag,
        site: TagSite,
        elif_sites: Vec<TagSite>,
        else_site: Option<TagSite>,
        children: Vec<Block>,
    }

    let mut stack: Vec<Open> = Vec::new();
    let mut roots: Vec<Block> = Vec::new();

    for site in sites {
        if site.tag.is_open() {
            stack.push(Open {
                tag: site.tag.clone(),
                site: site.clone(),
                elif_sites: Vec::new(),
                else_site: None,
                children: Vec::new(),
            });
            continue;
        }

        if let Tag::Elif(_) = site.tag {
            let Some(open) = stack.last_mut() else {
                return Err(BindingError::UnexpectedTag {
                    part: part.to_owned(),
                    span: site.span.clone(),
                });
            };
            if !matches!(open.tag, Tag::IfStart(_)) {
                return Err(BindingError::MismatchedBlock {
                    part: part.to_owned(),
                    open: open.site.span.clone(),
                    close: site.span.clone(),
                });
            }
            if let Some(else_site) = &open.else_site {
                return Err(BindingError::MultipleTagsInBlock {
                    part: part.to_owned(),
                    path: open.site.path.clone(),
                    first: else_site.span.clone(),
                    second: site.span.clone(),
                });
            }
            open.elif_sites.push(site.clone());
            continue;
        }

        if matches!(site.tag, Tag::Else) {
            let Some(open) = stack.last_mut() else {
                return Err(BindingError::UnexpectedTag {
                    part: part.to_owned(),
                    span: site.span.clone(),
                });
            };
            if !matches!(open.tag, Tag::IfStart(_)) {
                return Err(BindingError::MismatchedBlock {
                    part: part.to_owned(),
                    open: open.site.span.clone(),
                    close: site.span.clone(),
                });
            }
            if open.else_site.is_some() {
                return Err(BindingError::MultipleTagsInBlock {
                    part: part.to_owned(),
                    path: open.site.path.clone(),
                    first: open
                        .else_site
                        .as_ref()
                        .map(|s| s.span.clone())
                        .unwrap_or_default(),
                    second: site.span.clone(),
                });
            }
            open.else_site = Some(site.clone());
            continue;
        }

        let Some(open) = stack.pop() else {
            return Err(BindingError::UnexpectedTag {
                part: part.to_owned(),
                span: site.span.clone(),
            });
        };

        if !site.tag.closes(&open.tag) {
            return Err(BindingError::MismatchedBlock {
                part: part.to_owned(),
                open: open.site.span.clone(),
                close: site.span.clone(),
            });
        }

        if open.site.scope != site.scope {
            return Err(BindingError::BodyCrossesContainer {
                part: part.to_owned(),
                open: scope_path(&open.site.scope),
                close: scope_path(&site.scope),
            });
        }

        let first_separator = open
            .elif_sites
            .first()
            .map(|site| site.index)
            .or_else(|| open.else_site.as_ref().map(|site| site.index));
        let then_body = open.site.index + 1..first_separator.unwrap_or(site.index);
        let else_body = open
            .else_site
            .as_ref()
            .map(|else_site| else_site.index + 1..site.index);

        let kind = match &open.tag {
            Tag::IfStart(condition) => BlockKind::Conditional {
                condition: condition.clone(),
                elifs: open
                    .elif_sites
                    .iter()
                    .filter_map(|site| match &site.tag {
                        Tag::Elif(condition) => Some(condition.clone()),
                        _ => None,
                    })
                    .collect(),
                has_else: open.else_site.is_some(),
            },
            Tag::ForStart { item, iterable } => {
                if let Scope::Blocks(container) = &open.site.scope
                    && let Some(info) = containers.iter().find(|info| &info.path == container)
                {
                    let wraps_table = then_body
                        .clone()
                        .any(|index| info.tables.get(index).copied().unwrap_or(false));
                    if wraps_table {
                        return Err(BindingError::LoopWrapsTable {
                            part: part.to_owned(),
                            span: open.site.span.clone(),
                        });
                    }
                }
                BlockKind::Loop {
                    item: item.clone(),
                    iterable: iterable.clone(),
                }
            }
            Tag::Elif(_) | Tag::Else | Tag::IfEnd | Tag::ForEnd => {
                return Err(BindingError::UnexpectedTag {
                    part: part.to_owned(),
                    span: site.span.clone(),
                });
            }
        };

        let block = Block {
            kind,
            scope: open.site.scope.clone(),
            open: open.site,
            close: site.clone(),
            elif_sites: open.elif_sites,
            else_site: open.else_site,
            then_body,
            else_body,
            children: open.children,
        };

        match stack.last_mut() {
            Some(parent) => parent.children.push(block),
            None => roots.push(block),
        }
    }

    if let Some(open) = stack.pop() {
        return Err(BindingError::UnclosedBlock {
            part: part.to_owned(),
            span: open.site.span.clone(),
        });
    }

    Ok(roots)
}

/// Parse the paragraphs that hold no structural tag.
fn collect_inline(
    paragraphs: &[BoundParagraph],
    rows: &[BoundRow],
    sites: &[TagSite],
    part: &str,
) -> Result<Vec<InlineContent>, BindingError> {
    let mut marker_paragraphs = vec![false; paragraphs.len()];
    for site in sites {
        if let Some(flag) = marker_paragraphs.get_mut(site.paragraph) {
            *flag = true;
        }
        if let Scope::Rows(_) = site.scope
            && let Some(row_index) = rows.iter().position(|row| row.path == site.path)
        {
            for (index, paragraph) in paragraphs.iter().enumerate() {
                if paragraph.enclosing_row == Some(row_index)
                    && let Some(flag) = marker_paragraphs.get_mut(index)
                {
                    *flag = true;
                }
            }
        }
    }

    let mut inline = Vec::new();
    for (index, paragraph) in paragraphs.iter().enumerate() {
        if marker_paragraphs.get(index).copied().unwrap_or(false) {
            continue;
        }
        let text = paragraph.text();
        if text.trim().is_empty() {
            continue;
        }
        let nodes = parse_covered(text).map_err(|message| BindingError::Syntax {
            part: part.to_owned(),
            message: format!("in paragraph {:?}: {message}", paragraph.path),
        })?;

        if contains_for(&nodes) && paragraph.enclosing_row.is_none() {
            return Err(BindingError::UnsupportedInlineLoop {
                part: part.to_owned(),
                path: paragraph.path.clone(),
            });
        }

        inline.push(InlineContent {
            paragraph: index,
            nodes,
        });
    }

    Ok(inline)
}

fn contains_for(nodes: &[AstNode]) -> bool {
    nodes.iter().any(|node| match node {
        AstNode::For(_) => true,
        AstNode::If(if_node) => {
            contains_for(&if_node.then_branch)
                || if_node
                    .else_branch
                    .as_ref()
                    .is_some_and(|branch| contains_for(branch))
        }
        _ => false,
    })
}

fn sibling_index(path: &[usize]) -> usize {
    path.last().copied().unwrap_or(0)
}

fn parent(path: &[usize]) -> Vec<usize> {
    let mut parent = path.to_vec();
    parent.pop();
    parent
}

fn scope_path(scope: &Scope) -> Vec<usize> {
    match scope {
        Scope::Blocks(path) | Scope::Rows(path) => path.clone(),
    }
}

fn contains(start: usize, end: usize, offset: usize) -> bool {
    if start == end {
        start == offset
    } else {
        start <= offset && offset < end
    }
}

fn covered(start: usize, end: usize, range: &TextSpan) -> bool {
    if start == end {
        range.start <= start && (start < range.end || start == range.start)
    } else {
        range.start <= start && end <= range.end
    }
}

/// Parse a whole string, rejecting trailing input the parser skipped.
fn parse_covered(text: &str) -> Result<Vec<AstNode>, String> {
    let nodes = crate::syntax::parse_template(text).map_err(|error| error.to_string())?;
    let mut cursor = 0;
    for node in &nodes {
        let span = node.span();
        if span.start != cursor {
            return Err(format!("unexpected template syntax at byte {cursor}"));
        }
        cursor = span.end;
    }
    if cursor != text.len() {
        return Err(format!("unexpected template syntax at byte {cursor}"));
    }
    Ok(nodes)
}

/// A raw block tag in a string.
struct RawTag {
    start: usize,
    end: usize,
    inner: Range<usize>,
}

/// Find every `{% ... %}` tag in a string.
///
/// Returns the offset of an unterminated tag.
fn scan_tags(text: &str) -> Result<Vec<RawTag>, usize> {
    let mut tags = Vec::new();
    let mut from = 0;

    while let Some(relative) = text[from..].find("{%") {
        let start = from + relative;
        let Some(close) = text[start + 2..].find("%}") else {
            return Err(start);
        };
        let end = start + 2 + close + 2;
        tags.push(RawTag {
            start,
            end,
            inner: start + 2..end - 2,
        });
        from = end;
        if from >= text.len() {
            break;
        }
    }

    Ok(tags)
}

/// Parse one raw tag.
fn parse_tag(raw: &RawTag, text: &str, offset: usize, part: &str) -> Result<Tag, BindingError> {
    let inner = text[raw.inner.clone()].trim();

    let unexpected = |part: &str, offset: usize, raw: &RawTag| BindingError::UnexpectedTag {
        part: part.to_owned(),
        span: offset + raw.start..offset + raw.end,
    };

    if inner == "else" {
        return Ok(Tag::Else);
    }
    if inner == "endif" {
        return Ok(Tag::IfEnd);
    }
    if inner == "endfor" {
        return Ok(Tag::ForEnd);
    }

    if let Some(rest) = inner.strip_prefix("if")
        && rest.starts_with(char::is_whitespace)
    {
        let expression = parse_expression(rest.trim()).map_err(|error| BindingError::Syntax {
            part: part.to_owned(),
            message: format!("in `{{% {inner} %}}`: {error}"),
        })?;
        return Ok(Tag::IfStart(expression));
    }

    if let Some(rest) = inner.strip_prefix("elif")
        && rest.starts_with(char::is_whitespace)
    {
        let expression = parse_expression(rest.trim()).map_err(|error| BindingError::Syntax {
            part: part.to_owned(),
            message: format!("in `{{% {inner} %}}`: {error}"),
        })?;
        return Ok(Tag::Elif(expression));
    }

    if let Some(rest) = inner.strip_prefix("for")
        && rest.starts_with(char::is_whitespace)
    {
        let body = rest.trim();
        let Some((item, iterable)) = body.split_once(" in ") else {
            return Err(unexpected(part, offset, raw));
        };
        let item = item.trim();
        if !is_identifier(item) {
            return Err(unexpected(part, offset, raw));
        }
        let iterable = parse_expression(iterable.trim()).map_err(|error| BindingError::Syntax {
            part: part.to_owned(),
            message: format!("in `{{% {inner} %}}`: {error}"),
        })?;
        return Ok(Tag::ForStart {
            item: item.to_owned(),
            iterable,
        });
    }

    Err(unexpected(part, offset, raw))
}

fn is_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_alphabetic() || first == '_' => {
            chars.all(|c| c.is_alphanumeric() || c == '_')
        }
        _ => false,
    }
}

fn delimiter_offset(text: &str) -> Option<usize> {
    let brace = text.find("{{");
    let block = text.find("{%");
    match (brace, block) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(index), None) | (None, Some(index)) => Some(index),
        (None, None) => None,
    }
}

/// The roles of the children of a block container.
struct ContainerInfo {
    path: Vec<usize>,
    tables: Vec<bool>,
}

struct Collector {
    part: String,
    text: String,
    paragraphs: Vec<BoundParagraph>,
    rows: Vec<BoundRow>,
    containers: Vec<ContainerInfo>,
    error: Option<BindingError>,
}

impl Collector {
    fn new(part: &str) -> Self {
        Self {
            part: part.to_owned(),
            text: String::new(),
            paragraphs: Vec::new(),
            rows: Vec::new(),
            containers: Vec::new(),
            error: None,
        }
    }

    fn walk(&mut self, element: &Element, path: &mut Vec<usize>, row: Option<usize>) {
        if self.error.is_some() {
            return;
        }

        if element.role() == Role::Opaque {
            if is_skipped_opaque(element.name()) {
                return;
            }
            let text = element.all_text();
            if let Some(offset) = delimiter_offset(&text) {
                self.error = Some(BindingError::TemplateInOpaqueElement {
                    part: self.part.clone(),
                    element: element.name().to_owned(),
                    offset,
                });
            }
            return;
        }

        if matches!(
            element.role(),
            Role::Document | Role::Body | Role::Cell | Role::BlockContainer
        ) {
            self.containers.push(ContainerInfo {
                path: path.clone(),
                tables: element
                    .children()
                    .iter()
                    .map(|child| match child {
                        Node::Element(child) => child.role() == Role::Table,
                        _ => false,
                    })
                    .collect(),
            });
        }

        let row_index = if element.role() == Role::Row {
            let index = self.rows.len();
            self.rows.push(BoundRow {
                path: path.clone(),
                table_path: parent(path),
                text_start: self.text.len(),
                text_end: self.text.len(),
                first_paragraph: self.paragraphs.len(),
            });
            Some(index)
        } else {
            row
        };

        if element.role() == Role::Paragraph {
            let projection = project(element);
            let text_start = self.text.len();
            self.text.push_str(projection.text());
            let text_end = self.text.len();
            self.paragraphs.push(BoundParagraph {
                path: path.clone(),
                text_start,
                text_end,
                enclosing_row: row_index,
                projection,
            });
        }

        for (index, child) in element.children().iter().enumerate() {
            if let Node::Element(child) = child {
                path.push(index);
                self.walk(child, path, row_index);
                path.pop();
            }
        }

        if let Some(index) = row_index
            && element.role() == Role::Row
            && let Some(row) = self.rows.get_mut(index)
        {
            row.text_end = self.text.len();
        }
    }
}

/// Elements whose text is not rendered and must not be scanned.
fn is_skipped_opaque(name: &str) -> bool {
    let local = name.rsplit(':').next().unwrap_or(name);
    matches!(local, "delText" | "instrText")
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
    use crate::domain::document::TextNode;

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

    fn text(value: &str) -> Node {
        Node::Text(TextNode::original(
            value.as_bytes().to_vec(),
            value.to_owned(),
        ))
    }

    fn run(value: &str) -> Node {
        Node::Element(element(
            "w:r",
            Role::Run,
            vec![Node::Element(element("w:t", Role::Text, vec![text(value)]))],
        ))
    }

    fn paragraph(value: &str) -> Node {
        Node::Element(element("w:p", Role::Paragraph, vec![run(value)]))
    }

    fn paragraph_runs(values: &[&str]) -> Node {
        Node::Element(element(
            "w:p",
            Role::Paragraph,
            values.iter().map(|value| run(value)).collect(),
        ))
    }

    fn cell(paragraphs: Vec<Node>) -> Node {
        Node::Element(element("w:tc", Role::Cell, paragraphs))
    }

    fn row(cells: Vec<Node>) -> Node {
        Node::Element(element("w:tr", Role::Row, cells))
    }

    fn table(rows: Vec<Node>) -> Node {
        Node::Element(element("w:tbl", Role::Table, rows))
    }

    fn document(children: Vec<Node>) -> Document {
        let body = element("w:body", Role::Body, children);
        let root = element("w:document", Role::Document, vec![Node::Element(body)]);
        Document::new(Vec::new(), root, Vec::new(), "w".to_owned())
    }

    fn bind_document(children: Vec<Node>) -> Result<BoundTemplate, BindingError> {
        bind(&document(children), "word/document.xml")
    }

    #[test]
    fn binds_paragraphs_in_document_order() {
        let bound = bind_document(vec![paragraph("Hello "), paragraph("{{name}}")]).unwrap();
        assert_eq!(bound.paragraphs().len(), 2);
        assert_eq!(bound.text(), "Hello {{name}}");
        assert_eq!(bound.inline().len(), 2);
    }

    #[test]
    fn a_variable_resolves_to_text_targets() {
        let bound = bind_document(vec![paragraph_runs(&["{{user.", "name}}"])]).unwrap();
        let content = &bound.inline()[0];
        let AstNode::Variable(variable) = &content.nodes[0] else {
            panic!("expected a variable");
        };
        let slices = bound
            .resolve_inline(content.paragraph, &(variable.span.start..variable.span.end))
            .unwrap();
        assert_eq!(slices.len(), 2);
        assert_eq!(slices[0].start, 0);
        assert_eq!(slices[1].end, 6);
    }

    #[test]
    fn binds_a_block_loop_across_paragraphs() {
        let bound = bind_document(vec![
            paragraph("{% for item in items %}"),
            paragraph("{{item.name}}"),
            paragraph("{% endfor %}"),
        ])
        .unwrap();
        assert_eq!(bound.blocks().len(), 1);
        let block = &bound.blocks()[0];
        assert!(matches!(block.kind, BlockKind::Loop { .. }));
        assert_eq!(block.then_body, 1..2);
        assert_eq!(bound.inline().len(), 1);
        assert_eq!(
            bound.paragraphs()[bound.inline()[0].paragraph].text(),
            "{{item.name}}"
        );
    }

    #[test]
    fn binds_a_block_conditional_with_branches() {
        let bound = bind_document(vec![
            paragraph("{% if admin %}"),
            paragraph("yes"),
            paragraph("{% else %}"),
            paragraph("no"),
            paragraph("{% endif %}"),
        ])
        .unwrap();
        let block = &bound.blocks()[0];
        assert!(matches!(
            block.kind,
            BlockKind::Conditional { has_else: true, .. }
        ));
        assert_eq!(block.then_body, 1..2);
        assert_eq!(block.else_body, Some(3..4));
    }

    #[test]
    fn binds_a_row_loop() {
        let bound = bind_document(vec![table(vec![
            row(vec![cell(vec![paragraph("{% for item in items %}")])]),
            row(vec![cell(vec![paragraph("{{item.name}}")])]),
            row(vec![cell(vec![paragraph("{% endfor %}")])]),
        ])])
        .unwrap();
        assert_eq!(bound.blocks().len(), 1);
        let block = &bound.blocks()[0];
        assert!(matches!(block.scope, Scope::Rows(_)));
        assert_eq!(block.then_body, 1..2);
        assert_eq!(bound.rows().len(), 3);
    }

    #[test]
    fn binds_an_inline_conditional() {
        let bound = bind_document(vec![paragraph("{% if a %}x{% endif %}")]).unwrap();
        assert!(bound.blocks().is_empty());
        assert_eq!(bound.inline().len(), 1);
        assert!(matches!(bound.inline()[0].nodes[0], AstNode::If(_)));
    }

    #[test]
    fn a_tag_sharing_its_paragraph_is_rejected() {
        let error = bind_document(vec![paragraph("{% endif %} trailing")]).unwrap_err();
        assert!(matches!(error, BindingError::TagSharesContainer { .. }));
    }

    #[test]
    fn a_body_that_crosses_a_container_is_rejected() {
        let error = bind_document(vec![
            paragraph("{% for item in items %}"),
            table(vec![row(vec![cell(vec![paragraph("{% endfor %}")])])]),
        ])
        .unwrap_err();
        assert!(matches!(error, BindingError::BodyCrossesContainer { .. }));
    }

    #[test]
    fn a_loop_wrapping_a_table_is_rejected() {
        let error = bind_document(vec![
            paragraph("{% for item in items %}"),
            table(vec![row(vec![cell(vec![paragraph("{{item.name}}")])])]),
            paragraph("{% endfor %}"),
        ])
        .unwrap_err();
        assert!(matches!(error, BindingError::LoopWrapsTable { .. }));
    }

    #[test]
    fn an_inline_loop_outside_a_row_is_rejected() {
        let error = bind_document(vec![paragraph(
            "{% for item in items %}{{item}}{% endfor %}",
        )])
        .unwrap_err();
        assert!(matches!(error, BindingError::UnsupportedInlineLoop { .. }));
    }

    #[test]
    fn an_inline_loop_inside_a_row_binds() {
        let bound = bind_document(vec![table(vec![row(vec![cell(vec![paragraph(
            "{% for item in items %}{{item}}{% endfor %}",
        )])])])])
        .unwrap();
        assert!(bound.blocks().is_empty());
        assert_eq!(bound.inline().len(), 1);
        assert!(matches!(bound.inline()[0].nodes[0], AstNode::For(_)));
    }

    #[test]
    fn two_structural_tags_in_one_block_are_rejected() {
        let error = bind_document(vec![paragraph("{% endif %}{% endfor %}")]).unwrap_err();
        assert!(matches!(error, BindingError::MultipleTagsInBlock { .. }));
    }

    #[test]
    fn an_unclosed_block_is_rejected() {
        let error = bind_document(vec![paragraph("{% if a %}")]).unwrap_err();
        assert!(matches!(error, BindingError::UnclosedBlock { .. }));
    }

    #[test]
    fn an_unexpected_tag_is_rejected() {
        let error = bind_document(vec![paragraph("{% endfor %}")]).unwrap_err();
        assert!(matches!(error, BindingError::UnexpectedTag { .. }));
    }

    #[test]
    fn a_mismatched_pair_is_rejected() {
        let error =
            bind_document(vec![paragraph("{% if a %}"), paragraph("{% endfor %}")]).unwrap_err();
        assert!(matches!(error, BindingError::MismatchedBlock { .. }));
    }

    #[test]
    fn template_inside_an_opaque_element_is_rejected() {
        let drawing = element(
            "w:drawing",
            Role::Opaque,
            vec![Node::Element(element(
                "a:t",
                Role::Opaque,
                vec![text("{{secret}}")],
            ))],
        );
        let error = bind_document(vec![Node::Element(drawing)]).unwrap_err();
        assert!(matches!(
            error,
            BindingError::TemplateInOpaqueElement { ref element, .. } if element == "w:drawing"
        ));
    }

    #[test]
    fn deleted_text_is_skipped() {
        let deleted = element("w:delText", Role::Opaque, vec![text("{{gone}}")]);
        let bound = bind_document(vec![
            paragraph("kept"),
            Node::Element(element("w:r", Role::Run, vec![Node::Element(deleted)])),
        ])
        .unwrap();
        assert_eq!(bound.text(), "kept");
    }

    #[test]
    fn maps_offsets_to_paragraphs() {
        let bound = bind_document(vec![paragraph("abc"), paragraph("def")]).unwrap();
        assert_eq!(bound.paragraph_at(0), Some(0));
        assert_eq!(bound.paragraph_at(2), Some(0));
        assert_eq!(bound.paragraph_at(3), Some(1));
        assert_eq!(bound.paragraph_at(5), Some(1));
        assert_eq!(bound.paragraph_at(6), None);
    }

    #[test]
    fn reports_paragraphs_fully_inside_a_range() {
        let bound = bind_document(vec![
            paragraph("{% for x in xs %}"),
            paragraph("{{x}}"),
            paragraph("{% endfor %}"),
        ])
        .unwrap();
        assert_eq!(
            bound.paragraphs_in_range(0..bound.text().len()),
            vec![0, 1, 2]
        );
        assert_eq!(bound.paragraphs_in_range(0..1), Vec::<usize>::new());
    }

    #[test]
    fn reports_unclosed_placeholders() {
        let error = bind_document(vec![paragraph("{{unclosed")]).unwrap_err();
        assert!(matches!(error, BindingError::Syntax { .. }));
    }

    #[test]
    fn reports_unknown_tags() {
        let error = bind_document(vec![paragraph("{% wat %}")]).unwrap_err();
        assert!(matches!(error, BindingError::UnexpectedTag { .. }));
    }
}
