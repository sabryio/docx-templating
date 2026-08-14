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
}

/// A render operation to apply to a document part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderOperation {
    /// Replace text in the logical text plane.
    TextReplacement(TextReplacement),

    /// Remove a block (paragraph-level) from the document.
    BlockRemoval {
        /// Start offset in logical text (inclusive).
        start: usize,
        /// End offset in logical text (exclusive).
        end: usize,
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
}
