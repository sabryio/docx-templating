//! Truthiness evaluation for conditional expressions.

use serde_json::Value;

/// Evaluate truthiness of a JSON value according to BR-020/BR-021.
///
/// Falsy values: `null`, `false`, `0`, `""`, `[]`, `{}`
/// Truthy values: all others
pub(crate) fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            // Both integer 0 and float 0.0 are falsy
            n.as_f64() != Some(0.0)
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use serde_json::json;

    #[test]
    fn test_null_is_falsy() {
        assert!(!is_truthy(&json!(null)));
    }

    #[test]
    fn test_false_is_falsy() {
        assert!(!is_truthy(&json!(false)));
    }

    #[test]
    fn test_zero_is_falsy() {
        assert!(!is_truthy(&json!(0)));
        assert!(!is_truthy(&json!(0.0)));
    }

    #[test]
    fn test_empty_string_is_falsy() {
        assert!(!is_truthy(&json!("")));
    }

    #[test]
    fn test_empty_array_is_falsy() {
        assert!(!is_truthy(&json!([])));
    }

    #[test]
    fn test_empty_object_is_falsy() {
        assert!(!is_truthy(&json!({})));
    }

    #[test]
    fn test_true_is_truthy() {
        assert!(is_truthy(&json!(true)));
    }

    #[test]
    fn test_nonzero_numbers_are_truthy() {
        assert!(is_truthy(&json!(1)));
        assert!(is_truthy(&json!(-1)));
        assert!(is_truthy(&json!(2.5)));
        assert!(is_truthy(&json!(-0.5)));
    }

    #[test]
    fn test_nonempty_string_is_truthy() {
        assert!(is_truthy(&json!("text")));
        assert!(is_truthy(&json!(" ")));
    }

    #[test]
    fn test_nonempty_array_is_truthy() {
        assert!(is_truthy(&json!([1])));
        assert!(is_truthy(&json!([null])));
    }

    #[test]
    fn test_nonempty_object_is_truthy() {
        assert!(is_truthy(&json!({"key": "value"})));
        assert!(is_truthy(&json!({"key": null})));
    }
}
