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

/// Configuration options for template rendering.
///
/// # Examples
///
/// ```
/// use docx_templater::{TemplateOptions, MissingValuePolicy};
///
/// let options = TemplateOptions::default()
///     .missing_value_policy(MissingValuePolicy::Empty);
/// ```
#[derive(Debug, Clone)]
pub struct TemplateOptions {
    /// Policy for missing variables.
    pub missing_value_policy: MissingValuePolicy,
}

impl TemplateOptions {
    /// Create options with a specific missing value policy.
    pub fn missing_value_policy(mut self, policy: MissingValuePolicy) -> Self {
        self.missing_value_policy = policy;
        self
    }
}

impl Default for TemplateOptions {
    fn default() -> Self {
        Self {
            missing_value_policy: MissingValuePolicy::Error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_policy_is_error() {
        assert_eq!(
            TemplateOptions::default().missing_value_policy,
            MissingValuePolicy::Error
        );
    }

    #[test]
    fn builder_sets_policy() {
        let opts = TemplateOptions::default().missing_value_policy(MissingValuePolicy::Empty);
        assert_eq!(opts.missing_value_policy, MissingValuePolicy::Empty);
    }
}
