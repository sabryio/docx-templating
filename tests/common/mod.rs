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

/// Create a Template from an InMemoryPackageSource.
#[allow(dead_code)]
pub fn template_from_source(
    source: docx_templater::package::InMemoryPackageSource,
) -> docx_templater::Template<docx_templater::package::InMemoryPackageSource> {
    docx_templater::Template::from_source(source).expect("Failed to create template from source")
}

/// Extract document.xml content from a RenderedDocument.
///
/// # Panics
///
/// Panics if the rendered document is not a valid ZIP or doesn't contain document.xml.
#[allow(dead_code)]
pub fn extract_document_xml(rendered: &docx_templater::RenderedDocument) -> String {
    use std::io::{Cursor, Read};
    use zip::ZipArchive;

    let cursor = Cursor::new(rendered.as_bytes());
    let mut archive = ZipArchive::new(cursor).expect("Failed to open rendered document as ZIP");
    let mut doc_file = archive
        .by_name("word/document.xml")
        .expect("document.xml not found in rendered document");

    let mut content = String::new();
    doc_file
        .read_to_string(&mut content)
        .expect("Failed to read document.xml");
    content
}
