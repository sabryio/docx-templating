//! Value-to-string conversion for document insertion.

use crate::engine::RenderError;
use serde_json::Value;

/// Convert a JSON value to string for document insertion.
///
/// - `String`: returned as-is
/// - `Number`: formatted (integers without decimal, floats with decimal point)
/// - `Boolean`: "true" or "false"
/// - `Null`/`Array`/`Object`: error (cannot convert to text)
pub(crate) fn value_to_string(value: &Value) -> crate::Result<String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i.to_string())
            } else if let Some(u) = n.as_u64() {
                Ok(u.to_string())
            } else if let Some(f) = n.as_f64() {
                Ok(f.to_string())
            } else {
                Ok(n.to_string())
            }
        }
        Value::Bool(b) => Ok(b.to_string()),
        Value::Null => Err(RenderError::CannotConvertToText {
            value_type: "null".to_string(),
        }
        .into()),
        Value::Array(_) => Err(RenderError::CannotConvertToText {
            value_type: "array".to_string(),
        }
        .into()),
        Value::Object(_) => Err(RenderError::CannotConvertToText {
            value_type: "object".to_string(),
        }
        .into()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use serde_json::json;

    #[test]
    fn test_string_passthrough() {
        assert_eq!(value_to_string(&json!("hello")).unwrap(), "hello");
        assert_eq!(value_to_string(&json!("")).unwrap(), "");
    }

    #[test]
    fn test_integer_formatting() {
        assert_eq!(value_to_string(&json!(42)).unwrap(), "42");
        assert_eq!(value_to_string(&json!(0)).unwrap(), "0");
        assert_eq!(value_to_string(&json!(-123)).unwrap(), "-123");
    }

    #[test]
    fn test_float_formatting() {
        assert_eq!(value_to_string(&json!(2.5)).unwrap(), "2.5");
        assert_eq!(value_to_string(&json!(-0.5)).unwrap(), "-0.5");
    }

    #[test]
    fn test_boolean_formatting() {
        assert_eq!(value_to_string(&json!(true)).unwrap(), "true");
        assert_eq!(value_to_string(&json!(false)).unwrap(), "false");
    }

    #[test]
    fn test_null_errors() {
        let result = value_to_string(&json!(null));
        assert!(result.is_err());
    }

    #[test]
    fn test_array_errors() {
        let result = value_to_string(&json!([1, 2, 3]));
        assert!(result.is_err());
    }

    #[test]
    fn test_object_errors() {
        let result = value_to_string(&json!({"key": "value"}));
        assert!(result.is_err());
    }
}
