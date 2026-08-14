//! Render plan — intermediate representation for template evaluation.
//!
//! The render plan describes *what* to change (character offset replacements,
//! block removals, loop expansions) without knowing *how* to change XML. This
//! maintains separation between the templating engine and DOCX-specific XML
//! manipulation.

use crate::syntax::ast::Node;

/// A plan for rendering a single document part.
///
/// Contains all operations to be applied to the part's XML,
/// expressed as character offsets in the logical text (TextPlane).
#[derive(Debug, Clone)]
pub struct RenderPlan {
    /// The name of the part being rendered (e.g., "word/document.xml").
    pub part_name: String,

    /// All operations to apply, in order.
    pub operations: Vec<RenderOperation>,
}

impl RenderPlan {
    /// Create a new render plan for a specific part.
    pub fn new(part_name: String) -> Self {
        Self {
            part_name,
            operations: Vec::new(),
        }
    }

    /// Add a text replacement to the plan.
    pub fn add_replacement(&mut self, replacement: TextReplacement) {
        self.operations
            .push(RenderOperation::TextReplacement(replacement));
    }

    /// Add a block removal to the plan.
    pub fn add_block_removal(&mut self, start: usize, end: usize) {
        self.operations
            .push(RenderOperation::BlockRemoval { start, end });
    }

    /// Add a paragraph removal to the plan.
    ///
    /// `indices` are the 0-based document-order paragraph indices to delete
    /// entirely from the XML, as returned by `TextPlane::paragraphs_in_range`.
    pub fn add_paragraph_removal(&mut self, indices: Vec<usize>) {
        if !indices.is_empty() {
            self.operations
                .push(RenderOperation::ParagraphRemoval { indices });
        }
    }

    /// Get all text replacements from the plan.
    pub fn text_replacements(&self) -> Vec<&TextReplacement> {
        self.operations
            .iter()
            .filter_map(|op| match op {
                RenderOperation::TextReplacement(r) => Some(r),
                _ => None,
            })
            .collect()
    }

    /// Get all block removals from the plan.
    pub fn block_removals(&self) -> Vec<(usize, usize)> {
        self.operations
            .iter()
            .filter_map(|op| match op {
                RenderOperation::BlockRemoval { start, end } => Some((*start, *end)),
                _ => None,
            })
            .collect()
    }

    /// Add a loop expansion to the plan.
    ///
    /// `tag_para_indices` are the `{% for %}` and `{% endfor %}` tag paragraphs
    /// to remove after expansion. `body_para_indices` are the template body
    /// paragraphs to clone per iteration. `iterations` holds one entry per
    /// array element with the resolved item value and the body AST to evaluate.
    pub fn add_loop_expansion(
        &mut self,
        tag_para_indices: Vec<usize>,
        body_para_indices: Vec<usize>,
        iterations: Vec<LoopIteration>,
    ) {
        self.operations
            .push(RenderOperation::LoopExpansion(LoopExpansion {
                tag_para_indices,
                body_para_indices,
                iterations,
            }));
    }

    /// Add a table-row loop expansion to the plan.
    ///
    /// `tag_row_indices` are the `{% for %}` and `{% endfor %}` tag rows to
    /// remove after expansion. `body_row_indices` are the template body rows
    /// to clone per iteration. `inline_tag_removals` holds fragment-relative
    /// text ranges to strip from each cloned copy (same-row case only).
    pub fn add_table_row_loop_expansion(
        &mut self,
        tag_row_indices: Vec<usize>,
        body_row_indices: Vec<usize>,
        iterations: Vec<LoopIteration>,
        inline_tag_removals: Vec<(usize, usize)>,
    ) {
        self.operations.push(RenderOperation::TableRowLoopExpansion(
            TableRowLoopExpansion {
                tag_row_indices,
                body_row_indices,
                iterations,
                inline_tag_removals,
            },
        ));
    }

    /// Add a row removal to the plan.
    ///
    /// `indices` are the 0-based document-order row indices to delete entirely
    /// from the XML, as returned by `TextPlane::rows_in_range`.
    pub fn add_row_removal(&mut self, indices: Vec<usize>) {
        if !indices.is_empty() {
            self.operations
                .push(RenderOperation::RowRemoval { indices });
        }
    }

    /// Get all paragraph removals from the plan as a flat, deduplicated, sorted
    /// list of paragraph indices.
    ///
    /// Multiple `ParagraphRemoval` operations are merged here so the render layer
    /// can pass a single sorted slice to `remove_paragraphs`.
    pub fn paragraph_removals(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = self
            .operations
            .iter()
            .filter_map(|op| match op {
                RenderOperation::ParagraphRemoval { indices } => Some(indices.iter().copied()),
                _ => None,
            })
            .flatten()
            .collect();
        indices.sort_unstable();
        indices.dedup();
        indices
    }

    /// Return all loop expansions in document order.
    pub fn loop_expansions(&self) -> Vec<&LoopExpansion> {
        self.operations
            .iter()
            .filter_map(|op| match op {
                RenderOperation::LoopExpansion(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    /// Return all table-row loop expansions in document order.
    pub fn table_row_loop_expansions(&self) -> Vec<&TableRowLoopExpansion> {
        self.operations
            .iter()
            .filter_map(|op| match op {
                RenderOperation::TableRowLoopExpansion(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    /// Get all row removals from the plan as a flat, deduplicated, sorted
    /// list of row indices.
    pub fn row_removals(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = self
            .operations
            .iter()
            .filter_map(|op| match op {
                RenderOperation::RowRemoval { indices } => Some(indices.iter().copied()),
                _ => None,
            })
            .flatten()
            .collect();
        indices.sort_unstable();
        indices.dedup();
        indices
    }
}

/// A render operation to apply to a document part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderOperation {
    /// Replace text in the logical text plane.
    TextReplacement(TextReplacement),

    /// Remove a contiguous text range within a single paragraph.
    ///
    /// Used for inline conditional tags whose opening/closing delimiters live
    /// inside one `<w:p>` element.
    BlockRemoval {
        /// Start offset in logical text (inclusive).
        start: usize,
        /// End offset in logical text (exclusive).
        end: usize,
    },

    /// Remove entire `<w:p>` elements from the XML.
    ///
    /// Used when a conditional block spans paragraph boundaries so that tag
    /// paragraphs and false-branch body paragraphs are deleted cleanly without
    /// leaving empty lines.
    ParagraphRemoval {
        /// 0-based document-order paragraph indices to delete.
        indices: Vec<usize>,
    },

    /// Remove entire `<w:tr>` elements from the XML.
    ///
    /// Used when a conditional block aligns with complete table rows so that
    /// tag rows and false-branch body rows are deleted without leaving empty
    /// rows in the table.
    RowRemoval {
        /// 0-based document-order row indices to delete.
        indices: Vec<usize>,
    },

    /// Expand a `{% for %}` loop into duplicated body paragraphs.
    ///
    /// The renderer clones the body paragraphs once per iteration, applies
    /// per-iteration variable substitution to each copy, inserts the results
    /// in place of the original template, then removes the tag paragraphs and
    /// the original body template.
    LoopExpansion(LoopExpansion),

    /// Expand a `{% for %}` loop into duplicated table rows.
    ///
    /// Mirrors `LoopExpansion` at the `<w:tr>` level. Tag rows (containing the
    /// `{% for %}` and `{% endfor %}` markers) are removed after expansion;
    /// body rows are cloned once per array element.
    TableRowLoopExpansion(TableRowLoopExpansion),
}

/// All data required to expand a single `{% for %}` loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopExpansion {
    /// Paragraph indices of the `{% for %}` and `{% endfor %}` tag lines.
    ///
    /// Removed after the expanded body is inserted.
    pub tag_para_indices: Vec<usize>,

    /// Paragraph indices of the loop body template (between the tags).
    ///
    /// These are the paragraphs cloned N times.  Also removed after expansion.
    pub body_para_indices: Vec<usize>,

    /// One entry per array element, in order.
    pub iterations: Vec<LoopIteration>,
}

/// A single loop iteration — the item value plus the body AST to render.
#[derive(Debug, Clone, PartialEq)]
pub struct LoopIteration {
    /// The current array element value for this iteration.
    pub item_value: serde_json::Value,

    /// The body AST nodes (cloned from the `ForNode.body`).
    ///
    /// Re-evaluated per iteration against a scoped context where `item_name`
    /// resolves to `item_value`.
    pub body_ast: Vec<Node>,

    /// The loop variable name (e.g. `"item"` for `{% for item in items %}`).
    pub item_name: String,
}

// Manual Eq impl: serde_json::Value doesn't implement Eq in all cases,
// but for our purposes structural equality is fine.
impl Eq for LoopIteration {}

/// All data required to expand a `{% for %}` loop over table rows.
///
/// Mirrors `LoopExpansion` at the `<w:tr>` level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRowLoopExpansion {
    /// Row indices of the `{% for %}` and `{% endfor %}` tag rows.
    ///
    /// Removed after the expanded body is inserted.
    pub tag_row_indices: Vec<usize>,

    /// Row indices of the loop body template rows (between the tags).
    ///
    /// These are the rows cloned N times. Also removed after expansion.
    pub body_row_indices: Vec<usize>,

    /// One entry per array element, in order.
    pub iterations: Vec<LoopIteration>,

    /// Inline tag-text ranges to remove from every cloned row copy.
    ///
    /// Used for the same-row case where `{% for %}` and `{% endfor %}` are
    /// text fragments inside the body row rather than separate rows.
    /// Each entry is a `(start, end)` byte offset pair in the body fragment's
    /// logical text (i.e. already fragment-relative / 0-based).
    /// Empty for the multi-row range case.
    pub inline_tag_removals: Vec<(usize, usize)>,
}

/// A single text replacement operation.
///
/// Describes replacing a range of characters in the logical text
/// (as extracted by TextPlane) with a new string value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextReplacement {
    /// Start offset in logical text (inclusive).
    pub start: usize,

    /// End offset in logical text (exclusive).
    pub end: usize,

    /// Replacement text (will be XML-escaped during application).
    pub replacement: String,
}

impl TextReplacement {
    /// Create a new text replacement.
    pub fn new(start: usize, end: usize, replacement: String) -> Self {
        Self {
            start,
            end,
            replacement,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn plan_starts_empty() {
        let plan = RenderPlan::new("word/document.xml".to_string());
        assert_eq!(plan.part_name, "word/document.xml");
        assert!(plan.operations.is_empty());
    }

    #[test]
    fn add_replacement() {
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_replacement(TextReplacement::new(0, 10, "Ada".to_string()));
        assert_eq!(plan.operations.len(), 1);
        assert_eq!(plan.text_replacements().len(), 1);
    }

    #[test]
    fn add_block_removal() {
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_block_removal(10, 20);
        assert_eq!(plan.operations.len(), 1);
        assert_eq!(plan.block_removals().len(), 1);
        assert_eq!(plan.block_removals()[0], (10, 20));
    }

    #[test]
    fn mixed_operations() {
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_replacement(TextReplacement::new(0, 5, "test".to_string()));
        plan.add_block_removal(10, 20);
        plan.add_replacement(TextReplacement::new(25, 30, "more".to_string()));

        assert_eq!(plan.operations.len(), 3);
        assert_eq!(plan.text_replacements().len(), 2);
        assert_eq!(plan.block_removals().len(), 1);
    }

    #[test]
    fn add_paragraph_removal() {
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_paragraph_removal(vec![0, 2]);
        assert_eq!(plan.operations.len(), 1);
        assert_eq!(plan.paragraph_removals(), vec![0, 2]);
    }

    #[test]
    fn paragraph_removals_are_deduplicated_and_sorted() {
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_paragraph_removal(vec![2, 0]);
        plan.add_paragraph_removal(vec![0, 1]);
        // After merge: [0, 0, 1, 2] → dedup+sort → [0, 1, 2]
        assert_eq!(plan.paragraph_removals(), vec![0, 1, 2]);
    }

    #[test]
    fn add_paragraph_removal_ignores_empty_vec() {
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_paragraph_removal(vec![]);
        assert_eq!(plan.operations.len(), 0);
    }

    #[test]
    fn add_loop_expansion_appended() {
        use crate::syntax::ast::{Expression, ForNode, Node, Path};
        use crate::syntax::Span;

        let iteration = LoopIteration {
            item_value: serde_json::json!("hello"),
            item_name: "tag".to_string(),
            body_ast: vec![Node::For(ForNode {
                item_name: "tag".to_string(),
                iterable: Expression::Path(Path::field("tags")),
                body: vec![],
                span: Span::new("test", 0, 0),
            })],
        };
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_loop_expansion(vec![0, 2], vec![1], vec![iteration]);
        assert_eq!(plan.loop_expansions().len(), 1);
        let exp = plan.loop_expansions()[0];
        assert_eq!(exp.tag_para_indices, vec![0, 2]);
        assert_eq!(exp.body_para_indices, vec![1]);
        assert_eq!(exp.iterations.len(), 1);
    }

    #[test]
    fn add_table_row_loop_expansion_appended() {
        let iteration = LoopIteration {
            item_value: serde_json::json!({"sku": "A1"}),
            item_name: "item".to_string(),
            body_ast: vec![],
        };
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_table_row_loop_expansion(vec![0, 2], vec![1], vec![iteration], vec![]);
        assert_eq!(plan.table_row_loop_expansions().len(), 1);
        let exp = plan.table_row_loop_expansions()[0];
        assert_eq!(exp.tag_row_indices, vec![0, 2]);
        assert_eq!(exp.body_row_indices, vec![1]);
        assert_eq!(exp.iterations.len(), 1);
    }

    #[test]
    fn add_row_removal_deduplicates_and_sorts() {
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_row_removal(vec![2, 0]);
        plan.add_row_removal(vec![0, 1]);
        assert_eq!(plan.row_removals(), vec![0, 1, 2]);
    }

    #[test]
    fn add_row_removal_ignores_empty_vec() {
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_row_removal(vec![]);
        assert_eq!(plan.operations.len(), 0);
    }
}
