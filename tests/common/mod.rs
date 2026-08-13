//! Common test utilities and fixtures.

use std::path::Path;

/// Load a fixture DOCX file from tests/fixtures/.
///
/// # Panics
///
/// Panics if the fixture file cannot be read.
#[allow(dead_code)]
pub fn load_fixture_docx(path: &str) -> Vec<u8> {
    let fixture_path = Path::new("tests/fixtures").join(path);
    std::fs::read(&fixture_path)
        .unwrap_or_else(|e| panic!("Failed to load fixture {}: {}", fixture_path.display(), e))
}

/// Load a fixture JSON file from tests/fixtures/.
///
/// # Panics
///
/// Panics if the fixture file cannot be read or parsed.
#[allow(dead_code)]
pub fn load_fixture_json(path: &str) -> serde_json::Value {
    let fixture_path = Path::new("tests/fixtures").join(path);
    let content = std::fs::read_to_string(&fixture_path)
        .unwrap_or_else(|e| panic!("Failed to load fixture {}: {}", fixture_path.display(), e));
    serde_json::from_str(&content)
        .unwrap_or_else(|e| panic!("Failed to parse JSON fixture {}: {}", fixture_path.display(), e))
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_utilities_compile() {
        // Verify test utilities compile
        assert!(true);
    }
}
