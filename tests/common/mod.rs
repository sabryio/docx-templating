//! Common test utilities and fixtures.

use std::path::Path;

/// Load a fixture file from `tests/fixtures/<path>`.
///
/// # Panics
///
/// Panics if the fixture file cannot be read.
#[allow(dead_code)]
pub fn load_fixture(path: &str) -> Vec<u8> {
    let fixture_path = Path::new("tests/fixtures").join(path);
    std::fs::read(&fixture_path)
        .unwrap_or_else(|e| panic!("Failed to load fixture {}: {}", fixture_path.display(), e))
}

/// Load a JSON fixture from `tests/fixtures/<path>`.
///
/// # Panics
///
/// Panics if the file cannot be read or is not valid JSON.
#[allow(dead_code)]
pub fn load_fixture_json(path: &str) -> serde_json::Value {
    let content = String::from_utf8(load_fixture(path)).expect("fixture is not valid UTF-8");
    serde_json::from_str(&content)
        .unwrap_or_else(|e| panic!("Failed to parse JSON fixture {}: {}", path, e))
}
