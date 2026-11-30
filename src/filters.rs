//! Value filters.
//!
//! A filter transforms the value of a placeholder before it is inserted:
//!
//! ```text
//! {{name | upper}}
//! {{nickname | default: "friend"}}
//! {{items | len}}
//! ```
//!
//! A filter receives the current value and its optional argument, and returns
//! the value for the next filter in the chain. The built in filters are
//! installed in [`FilterRegistry::default`], and a caller can add or replace one
//! with [`TemplateOptions::filter`](crate::TemplateOptions::filter).

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use serde_json::Value;

/// A filter function.
///
/// The first argument is the current value, the second is the filter argument
/// written after a colon in the template, such as `"n/a"` in
/// `{{name | default: "n/a"}}`.
pub type FilterFn = dyn Fn(&Value, Option<&str>) -> Result<Value, FilterError> + Send + Sync;

/// An error raised by a filter.
///
/// The message is shown as the reason in [`RenderError::FilterFailed`].
///
/// [`RenderError::FilterFailed`]: crate::RenderError::FilterFailed
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct FilterError {
    message: String,
}

impl FilterError {
    /// Create a filter error with a human readable reason.
    ///
    /// # Examples
    ///
    /// ```
    /// use docx_templater::FilterError;
    ///
    /// let error = FilterError::new("value is not a string");
    /// assert_eq!(error.to_string(), "value is not a string");
    /// ```
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// A named set of filters.
///
/// [`TemplateOptions::default`](crate::TemplateOptions::default) carries the
/// built in filters. Registering a filter with the same name replaces the built
/// in one for that set of options.
///
/// # Examples
///
/// ```
/// use docx_templater::{FilterError, FilterRegistry};
/// use serde_json::Value;
///
/// let mut registry = FilterRegistry::default();
/// registry.insert("shout", |value, _| {
///     let text = value
///         .as_str()
///         .ok_or_else(|| FilterError::new("value is not a string"))?;
///     Ok(Value::String(format!("{}!", text.to_uppercase())))
/// });
///
/// assert!(registry.contains("shout"));
/// assert!(registry.contains("upper"));
/// ```
#[derive(Clone)]
pub struct FilterRegistry {
    filters: HashMap<String, Arc<FilterFn>>,
}

impl FilterRegistry {
    /// Create a registry with the built in filters.
    ///
    /// The built in filters are `upper`, `lower`, `trim`, `default`, `len` and
    /// `join`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a filter, replacing any filter with the same name.
    ///
    /// # Examples
    ///
    /// ```
    /// use docx_templater::FilterRegistry;
    /// use serde_json::Value;
    ///
    /// let mut registry = FilterRegistry::default();
    /// registry.insert("wrap", |value, argument| {
    ///     let open = argument.unwrap_or("[");
    ///     Ok(Value::String(format!("{open}{value}")))
    /// });
    /// ```
    pub fn insert<F>(&mut self, name: impl Into<String>, filter: F)
    where
        F: Fn(&Value, Option<&str>) -> Result<Value, FilterError> + Send + Sync + 'static,
    {
        self.filters.insert(name.into(), Arc::new(filter));
    }

    /// Get a filter by name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&FilterFn> {
        self.filters.get(name).map(Arc::as_ref)
    }

    /// Whether a filter with this name is registered.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.filters.contains_key(name)
    }

    /// Remove a filter and report whether it was present.
    pub fn remove(&mut self, name: &str) -> bool {
        self.filters.remove(name).is_some()
    }

    /// Number of registered filters.
    #[must_use]
    pub fn len(&self) -> usize {
        self.filters.len()
    }

    /// Whether no filter is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.filters.is_empty()
    }
}

impl Default for FilterRegistry {
    fn default() -> Self {
        let mut filters = HashMap::new();
        filters.insert("upper".to_owned(), Arc::new(upper) as Arc<FilterFn>);
        filters.insert("lower".to_owned(), Arc::new(lower) as Arc<FilterFn>);
        filters.insert("trim".to_owned(), Arc::new(trim) as Arc<FilterFn>);
        filters.insert("default".to_owned(), Arc::new(default) as Arc<FilterFn>);
        filters.insert("len".to_owned(), Arc::new(len) as Arc<FilterFn>);
        filters.insert("join".to_owned(), Arc::new(join) as Arc<FilterFn>);
        Self { filters }
    }
}

impl fmt::Debug for FilterRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut names: Vec<&str> = self.filters.keys().map(String::as_str).collect();
        names.sort_unstable();
        f.debug_struct("FilterRegistry")
            .field("names", &names)
            .finish()
    }
}

/// Convert a scalar value to text for a filter that works on strings.
fn as_text(value: &Value) -> Result<String, FilterError> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        Value::Bool(value) => Ok(value.to_string()),
        Value::Null => Err(FilterError::new("value is null")),
        Value::Array(_) => Err(FilterError::new("value is an array")),
        Value::Object(_) => Err(FilterError::new("value is an object")),
    }
}

fn upper(value: &Value, _argument: Option<&str>) -> Result<Value, FilterError> {
    Ok(Value::String(as_text(value)?.to_uppercase()))
}

fn lower(value: &Value, _argument: Option<&str>) -> Result<Value, FilterError> {
    Ok(Value::String(as_text(value)?.to_lowercase()))
}

fn trim(value: &Value, _argument: Option<&str>) -> Result<Value, FilterError> {
    Ok(Value::String(as_text(value)?.trim().to_owned()))
}

fn default(value: &Value, argument: Option<&str>) -> Result<Value, FilterError> {
    let fallback = argument.ok_or_else(|| {
        FilterError::new("default needs a fallback value, for example | default: \"n/a\"")
    })?;
    if value.is_null() {
        Ok(Value::String(fallback.to_owned()))
    } else {
        Ok(value.clone())
    }
}

fn len(value: &Value, _argument: Option<&str>) -> Result<Value, FilterError> {
    let length = match value {
        Value::String(text) => text.chars().count(),
        Value::Array(items) => items.len(),
        Value::Object(map) => map.len(),
        Value::Null => 0,
        Value::Number(_) | Value::Bool(_) => {
            return Err(FilterError::new(
                "len needs a string, array or object, not a scalar",
            ));
        }
    };
    Ok(Value::from(length as u64))
}

fn join(value: &Value, argument: Option<&str>) -> Result<Value, FilterError> {
    let separator = argument.unwrap_or(", ");
    let Value::Array(items) = value else {
        return Err(FilterError::new("join needs an array"));
    };

    let mut parts = Vec::with_capacity(items.len());
    for item in items {
        parts.push(as_text(item)?);
    }
    Ok(Value::String(parts.join(separator)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use serde_json::json;

    fn call(registry: &FilterRegistry, name: &str, value: Value, argument: Option<&str>) -> Value {
        let filter = registry.get(name).expect("filter must exist");
        filter(&value, argument).expect("filter must succeed")
    }

    #[test]
    fn builtins_are_registered() {
        let registry = FilterRegistry::default();
        for name in ["upper", "lower", "trim", "default", "len", "join"] {
            assert!(registry.contains(name), "{name}");
        }
    }

    #[test]
    fn upper_lower_and_trim_change_text() {
        let registry = FilterRegistry::default();
        assert_eq!(call(&registry, "upper", json!("Ada"), None), json!("ADA"));
        assert_eq!(call(&registry, "lower", json!("Ada"), None), json!("ada"));
        assert_eq!(call(&registry, "trim", json!(" Ada "), None), json!("Ada"));
    }

    #[test]
    fn string_filters_format_scalars() {
        let registry = FilterRegistry::default();
        assert_eq!(call(&registry, "upper", json!(42), None), json!("42"));
        assert_eq!(call(&registry, "upper", json!(true), None), json!("TRUE"));
    }

    #[test]
    fn string_filters_reject_structured_values() {
        let registry = FilterRegistry::default();
        let filter = registry.get("upper").unwrap();
        assert!(filter(&json!([1]), None).is_err());
        assert!(filter(&json!({"a": 1}), None).is_err());
        assert!(filter(&json!(null), None).is_err());
    }

    #[test]
    fn default_replaces_null_only() {
        let registry = FilterRegistry::default();
        assert_eq!(
            call(&registry, "default", json!(null), Some("n/a")),
            json!("n/a")
        );
        assert_eq!(
            call(&registry, "default", json!("Ada"), Some("n/a")),
            json!("Ada")
        );
        assert_eq!(
            call(&registry, "default", json!(""), Some("n/a")),
            json!("")
        );
    }

    #[test]
    fn default_requires_an_argument() {
        let registry = FilterRegistry::default();
        assert!(registry.get("default").unwrap()(&json!(null), None).is_err());
    }

    #[test]
    fn len_counts_text_array_and_object() {
        let registry = FilterRegistry::default();
        assert_eq!(call(&registry, "len", json!("héllo"), None), json!(5));
        assert_eq!(call(&registry, "len", json!([1, 2, 3]), None), json!(3));
        assert_eq!(call(&registry, "len", json!({"a": 1}), None), json!(1));
        assert_eq!(call(&registry, "len", json!(null), None), json!(0));
    }

    #[test]
    fn join_uses_the_argument_as_separator() {
        let registry = FilterRegistry::default();
        assert_eq!(
            call(&registry, "join", json!(["a", "b"]), Some(" + ")),
            json!("a + b")
        );
        assert_eq!(
            call(&registry, "join", json!(["a", "b"]), None),
            json!("a, b")
        );
    }

    #[test]
    fn join_rejects_a_non_array() {
        let registry = FilterRegistry::default();
        assert!(registry.get("join").unwrap()(&json!("a"), None).is_err());
    }

    #[test]
    fn insert_replaces_a_builtin() {
        let mut registry = FilterRegistry::default();
        registry.insert("upper", |value, _| Ok(value.clone()));
        assert_eq!(call(&registry, "upper", json!("Ada"), None), json!("Ada"));
    }

    #[test]
    fn remove_reports_whether_the_filter_was_present() {
        let mut registry = FilterRegistry::default();
        assert!(registry.remove("upper"));
        assert!(!registry.remove("upper"));
        assert!(!registry.contains("upper"));
    }

    #[test]
    fn debug_lists_the_names() {
        let registry = FilterRegistry::default();
        let rendered = format!("{registry:?}");
        assert!(rendered.contains("upper"), "{rendered}");
        assert!(rendered.contains("join"), "{rendered}");
    }
}
