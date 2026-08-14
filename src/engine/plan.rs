//! Render plan — intermediate representation for template evaluation.
//!
//! The render plan describes *what* to change (character offset replacements,
//! block removals) without knowing *how* to change XML. This maintains separation
//! between the templating engine and DOCX-specific XML manipulation.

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
}
