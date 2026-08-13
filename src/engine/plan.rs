//! Render plan — intermediate representation for template evaluation.
//!
//! The render plan describes *what* to change (character offset replacements)
//! without knowing *how* to change XML. This maintains separation between
//! the templating engine and DOCX-specific XML manipulation.

/// A plan for rendering a single document part.
///
/// Contains all text replacements to be applied to the part's XML,
/// expressed as character offsets in the logical text (TextPlane).
#[derive(Debug, Clone)]
pub struct RenderPlan {
    /// The name of the part being rendered (e.g., "word/document.xml").
    pub part_name: String,

    /// All text replacements to apply, in order.
    pub replacements: Vec<TextReplacement>,
}

impl RenderPlan {
    /// Create a new render plan for a specific part.
    pub fn new(part_name: String) -> Self {
        Self {
            part_name,
            replacements: Vec::new(),
        }
    }

    /// Add a text replacement to the plan.
    pub fn add_replacement(&mut self, replacement: TextReplacement) {
        self.replacements.push(replacement);
    }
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
        assert!(plan.replacements.is_empty());
    }

    #[test]
    fn add_replacement() {
        let mut plan = RenderPlan::new("word/document.xml".to_string());
        plan.add_replacement(TextReplacement::new(0, 10, "Ada".to_string()));
        assert_eq!(plan.replacements.len(), 1);
    }
}
