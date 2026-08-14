//! Path resolution through JSON structures.

use crate::engine::RenderError;
use crate::syntax::ast::{Path, PathSegment};
use serde_json::Value;

/// Resolve a path against a JSON value.
///
/// Returns `Ok(Some(&value))` if the path exists,
/// `Ok(None)` if the path is valid but doesn't exist (missing field/index),
/// `Err(...)` if path traversal encounters a type mismatch.
pub(crate) fn resolve_path<'a>(root: &'a Value, path: &Path) -> crate::Result<Option<&'a Value>> {
    let mut current = root;

    for segment in &path.segments {
        match segment {
            PathSegment::Current => {
                // Current item requires loop scope context (Phase 5+)
                return Err(RenderError::CurrentItemOutsideLoop.into());
            }
            PathSegment::Field(name) => match current {
                Value::Object(map) => match map.get(name) {
                    Some(value) => current = value,
                    None => return Ok(None),
                },
                _ => {
                    return Err(RenderError::TypeMismatch {
                        expected: "object",
                        actual: type_name(current),
                        path: path_to_string(path),
                        part: None,
                    }
                    .into());
                }
            },
            PathSegment::Index(idx) => match current {
                Value::Array(arr) => match arr.get(*idx) {
                    Some(value) => current = value,
                    None => return Ok(None),
                },
                _ => {
                    return Err(RenderError::TypeMismatch {
                        expected: "array",
                        actual: type_name(current),
                        path: path_to_string(path),
                        part: None,
                    }
                    .into());
                }
            },
        }
    }

    Ok(Some(current))
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn path_to_string(path: &Path) -> String {
    path.segments
        .iter()
        .map(|seg| match seg {
            PathSegment::Field(name) => name.clone(),
            PathSegment::Index(idx) => idx.to_string(),
            PathSegment::Current => ".".to_string(),
        })
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use serde_json::json;

    #[test]
    fn test_resolve_top_level_field() {
        let root = json!({ "name": "Ada" });
        let path = Path::field("name");

        let result = resolve_path(&root, &path).unwrap();
        assert_eq!(result, Some(&json!("Ada")));
    }

    #[test]
    fn test_resolve_nested_field() {
        let root = json!({ "user": { "name": "Ada" } });
        let path = Path::new(vec![
            PathSegment::Field("user".to_string()),
            PathSegment::Field("name".to_string()),
        ]);

        let result = resolve_path(&root, &path).unwrap();
        assert_eq!(result, Some(&json!("Ada")));
    }

    #[test]
    fn test_resolve_array_index() {
        let root = json!({ "items": ["apple", "banana"] });
        let path = Path::new(vec![
            PathSegment::Field("items".to_string()),
            PathSegment::Index(0),
        ]);

        let result = resolve_path(&root, &path).unwrap();
        assert_eq!(result, Some(&json!("apple")));
    }

    #[test]
    fn test_resolve_missing_field_returns_none() {
        let root = json!({ "name": "Ada" });
        let path = Path::field("missing");

        let result = resolve_path(&root, &path).unwrap();
        assert_eq!(result, None);
    }

    #[test]
    fn test_resolve_out_of_bounds_index_returns_none() {
        let root = json!({ "items": ["apple"] });
        let path = Path::new(vec![
            PathSegment::Field("items".to_string()),
            PathSegment::Index(5),
        ]);

        let result = resolve_path(&root, &path).unwrap();
        assert_eq!(result, None);
    }

    #[test]
    fn test_resolve_field_on_non_object_errors() {
        let root = json!({ "items": ["apple"] });
        let path = Path::new(vec![
            PathSegment::Field("items".to_string()),
            PathSegment::Field("name".to_string()),
        ]);

        let result = resolve_path(&root, &path);
        assert!(result.is_err());
    }

    #[test]
    fn test_resolve_index_on_non_array_errors() {
        let root = json!({ "user": { "name": "Ada" } });
        let path = Path::new(vec![
            PathSegment::Field("user".to_string()),
            PathSegment::Index(0),
        ]);

        let result = resolve_path(&root, &path);
        assert!(result.is_err());
    }

    #[test]
    fn test_resolve_current_item_outside_loop_errors() {
        let root = json!("value");
        let path = Path::current();

        let result = resolve_path(&root, &path);
        assert!(result.is_err());
    }
}
