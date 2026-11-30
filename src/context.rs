//! Template context and data lookup.
//!
//! Provides the [`Context`] type for supplying data to templates.

#[cfg(test)]
use crate::syntax::ast::Path;
use serde::Serialize;
use serde_json::Value;

/// Template data context wrapping JSON values.
///
/// Provides path resolution for template evaluation.
///
/// # Examples
///
/// ```
/// use docx_templater::Context;
/// use serde_json::json;
///
/// // From JSON
/// let ctx = Context::from_json(json!({
///     "user": {
///         "name": "Ada Lovelace"
///     }
/// }));
/// ```
#[derive(Debug, Clone)]
pub struct Context {
    root: Value,
}

impl Context {
    /// Create context from a JSON value.
    pub fn from_json(value: Value) -> Self {
        Self { root: value }
    }

    /// Create context from any serializable type.
    ///
    /// # Errors
    ///
    /// Returns error if serialization to JSON fails.
    ///
    /// # Examples
    ///
    /// ```
    /// use docx_templater::Context;
    /// use serde::Serialize;
    ///
    /// #[derive(Serialize)]
    /// struct User {
    ///     name: String,
    ///     age: u32,
    /// }
    ///
    /// let user = User { name: "Ada".into(), age: 36 };
    /// let ctx = Context::from_serialize(&user).unwrap();
    /// ```
    pub fn from_serialize<T: Serialize>(value: &T) -> crate::Result<Self> {
        let json = serde_json::to_value(value).map_err(ContextError::Serialization)?;
        Ok(Self::from_json(json))
    }

    /// Resolve a path to a value reference.
    ///
    /// Returns `Ok(Some(&value))` if path exists,
    /// `Ok(None)` if path is valid but doesn't exist,
    /// `Err(...)` if path traversal encounters type mismatches.
    ///
    /// Paths are an internal representation, so this helper is crate visible
    /// only. Callers outside the crate reach values by rendering a template.
    #[cfg(test)]
    pub(crate) fn resolve(&self, path: &Path) -> crate::Result<Option<&Value>> {
        crate::domain::engine::resolve_path(&self.root, path).map_err(crate::Error::from)
    }

    /// Get the root value (internal use).
    pub(crate) fn root(&self) -> &Value {
        &self.root
    }
}

impl From<Value> for Context {
    fn from(value: Value) -> Self {
        Self::from_json(value)
    }
}

/// Context error type.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ContextError {
    /// Serialization to JSON failed.
    #[error("failed to serialize value to JSON: {0}")]
    Serialization(#[source] serde_json::Error),
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::syntax::ast::PathSegment;
    use serde::Serialize;
    use serde_json::json;

    #[test]
    fn test_from_json() {
        let ctx = Context::from_json(json!({"name": "Ada"}));
        assert!(ctx.root().is_object());
    }

    #[test]
    fn test_from_value_trait() {
        let ctx: Context = json!({"name": "Ada"}).into();
        assert!(ctx.root().is_object());
    }

    #[test]
    fn test_from_serialize() {
        #[derive(Serialize)]
        struct User {
            name: String,
            age: u32,
        }

        let user = User {
            name: "Ada".to_string(),
            age: 36,
        };
        let ctx = Context::from_serialize(&user).unwrap();

        let path = Path::field("name");
        let value = ctx.resolve(&path).unwrap();
        assert_eq!(value, Some(&json!("Ada")));
    }

    #[test]
    fn test_resolve_top_level() {
        let ctx = Context::from_json(json!({"name": "Ada"}));
        let path = Path::field("name");

        let value = ctx.resolve(&path).unwrap();
        assert_eq!(value, Some(&json!("Ada")));
    }

    #[test]
    fn test_resolve_nested() {
        let ctx = Context::from_json(json!({
            "user": {
                "name": "Ada",
                "age": 36
            }
        }));

        let path = Path::new(vec![
            PathSegment::Field("user".to_string()),
            PathSegment::Field("name".to_string()),
        ]);

        let value = ctx.resolve(&path).unwrap();
        assert_eq!(value, Some(&json!("Ada")));
    }

    #[test]
    fn test_resolve_missing_returns_none() {
        let ctx = Context::from_json(json!({"name": "Ada"}));
        let path = Path::field("missing");

        let value = ctx.resolve(&path).unwrap();
        assert_eq!(value, None);
    }

    #[test]
    fn test_resolve_type_mismatch_errors() {
        let ctx = Context::from_json(json!({"items": [1, 2, 3]}));
        let path = Path::new(vec![
            PathSegment::Field("items".to_string()),
            PathSegment::Field("name".to_string()),
        ]);

        let result = ctx.resolve(&path);
        assert!(result.is_err());
    }
}
