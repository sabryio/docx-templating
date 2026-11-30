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

/// Load a raw XML fixture from `tests/fixtures/<path>`.
///
/// Convenience wrapper around `load_fixture` that makes the intent clear at
/// call sites dealing with XML fragment files in `tests/fixtures/xml/`.
#[allow(dead_code)]
pub fn load_xml_fixture(path: &str) -> Vec<u8> {
    load_fixture(path)
}

/// Create a Template from an InMemoryPackageSource.
#[allow(dead_code)]
pub fn template_from_source(
    source: docx_templating::package::InMemoryPackageSource,
) -> docx_templating::Template<docx_templating::package::InMemoryPackageSource> {
    docx_templating::Template::from_source(source).expect("Failed to create template from source")
}

/// Build a minimal in-memory package around one `word/document.xml`.
#[allow(dead_code)]
pub fn source_from_document_xml(
    document_xml: &[u8],
) -> docx_templating::package::InMemoryPackageSource {
    let mut source = docx_templating::package::InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );
    source.add_part("word/document.xml", document_xml.to_vec());
    source
}

/// Create a Template around one `word/document.xml`.
#[allow(dead_code)]
pub fn template_from_document_xml(
    document_xml: &[u8],
) -> docx_templating::Result<
    docx_templating::Template<docx_templating::package::InMemoryPackageSource>,
> {
    docx_templating::Template::from_source(source_from_document_xml(document_xml))
}

/// Extract document.xml content from a RenderedDocument.
///
/// # Panics
///
/// Panics if the rendered document is not a valid ZIP or doesn't contain
/// `word/document.xml`.
#[allow(dead_code)]
pub fn extract_document_xml(rendered: &docx_templating::RenderedDocument) -> String {
    extract_part_xml(rendered, "word/document.xml")
}

/// Extract the content of any named part from a RenderedDocument ZIP.
///
/// Useful for testing multi-part renders (headers, footers) in Phase 9+.
///
/// # Panics
///
/// Panics if the rendered document is not a valid ZIP or the named part is
/// absent.
#[allow(dead_code)]
pub fn extract_part_xml(rendered: &docx_templating::RenderedDocument, part: &str) -> String {
    String::from_utf8(extract_part_bytes(rendered, part)).expect("part is not valid UTF-8")
}

/// Extract the raw bytes of any named part from a RenderedDocument ZIP.
///
/// # Panics
///
/// Panics if the rendered document is not a valid ZIP or the named part is
/// absent.
#[allow(dead_code)]
pub fn extract_part_bytes(rendered: &docx_templating::RenderedDocument, part: &str) -> Vec<u8> {
    use std::io::{Cursor, Read};
    use zip::ZipArchive;

    let cursor = Cursor::new(rendered.as_bytes());
    let mut archive = ZipArchive::new(cursor).expect("Failed to open rendered document as ZIP");
    let mut file = archive
        .by_name(part)
        .unwrap_or_else(|_| panic!("{} not found in rendered document", part));

    let mut content = Vec::new();
    file.read_to_end(&mut content).expect("Failed to read part");
    content
}
