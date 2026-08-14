//! Template rendering options and policies.

/// Policy for handling missing values during rendering.
///
/// Controls what happens when a variable path (e.g., `{{user.missing}}`)
/// resolves to `None` in the context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingValuePolicy {
    /// Return an error when a variable is missing.
    ///
    /// This is the default behavior, providing fail-fast validation
    /// that all required template variables are present in the context.
    Error,

    /// Replace missing variables with empty string.
    ///
    /// Use when optional variables should render as blank text
    /// rather than failing the entire render operation.
    Empty,

    /// Keep the original placeholder text.
    ///
    /// Use when you want to preserve `{{variable}}` syntax in the output
    /// for variables that are not found in the context.
    KeepPlaceholder,
}

/// Policy for handling newline characters (`\n`, `\r\n`) in resolved variable values.
///
/// DOCX ignores literal newline characters inside `<w:t>` elements. This policy
/// controls how the render layer converts them into visible line breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineBreakPolicy {
    /// Insert a Word soft line break (`<w:br w:type="textWrapping"/>`) between
    /// each line segment.
    ///
    /// All segments stay within the same `<w:p>` and `<w:r>`. This is the
    /// default because it requires no structural changes to the paragraph.
    #[default]
    InsertWordBreak,

    /// Split the containing `<w:p>` into N separate paragraphs — one per line
    /// segment — each inheriting the `<w:pPr>` and `<w:rPr>` of the original.
    ///
    /// Use when downstream consumers need true paragraph boundaries, e.g. for
    /// independent paragraph formatting or mail-merge scenarios.
    SplitParagraph,
}

/// Configuration options for template rendering.
///
/// # Examples
///
/// ```
/// use docx_templater::{TemplateOptions, MissingValuePolicy, LineBreakPolicy};
///
/// let options = TemplateOptions::default()
///     .missing_value_policy(MissingValuePolicy::Empty)
///     .line_break_policy(LineBreakPolicy::SplitParagraph);
/// ```
#[derive(Debug, Clone)]
pub struct TemplateOptions {
    /// Policy for missing variables.
    pub missing_value_policy: MissingValuePolicy,
    /// Policy for newline characters in resolved values.
    pub line_break_policy: LineBreakPolicy,
}

impl TemplateOptions {
    /// Set the missing value policy.
    pub fn missing_value_policy(mut self, policy: MissingValuePolicy) -> Self {
        self.missing_value_policy = policy;
        self
    }

    /// Set the line break policy.
    pub fn line_break_policy(mut self, policy: LineBreakPolicy) -> Self {
        self.line_break_policy = policy;
        self
    }
}

impl Default for TemplateOptions {
    fn default() -> Self {
        Self {
            missing_value_policy: MissingValuePolicy::Error,
            line_break_policy: LineBreakPolicy::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_missing_policy_is_error() {
        assert_eq!(
            TemplateOptions::default().missing_value_policy,
            MissingValuePolicy::Error
        );
    }

    #[test]
    fn default_line_break_policy_is_insert_word_break() {
        assert_eq!(
            TemplateOptions::default().line_break_policy,
            LineBreakPolicy::InsertWordBreak,
        );
    }

    #[test]
    fn builder_sets_missing_policy() {
        let opts = TemplateOptions::default().missing_value_policy(MissingValuePolicy::Empty);
        assert_eq!(opts.missing_value_policy, MissingValuePolicy::Empty);
    }

    #[test]
    fn builder_sets_line_break_policy() {
        let opts = TemplateOptions::default().line_break_policy(LineBreakPolicy::SplitParagraph);
        assert_eq!(opts.line_break_policy, LineBreakPolicy::SplitParagraph);
    }

    #[test]
    fn builder_is_composable() {
        let opts = TemplateOptions::default()
            .missing_value_policy(MissingValuePolicy::Empty)
            .line_break_policy(LineBreakPolicy::SplitParagraph);
        assert_eq!(opts.missing_value_policy, MissingValuePolicy::Empty);
        assert_eq!(opts.line_break_policy, LineBreakPolicy::SplitParagraph);
    }
}
