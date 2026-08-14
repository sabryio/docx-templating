//! Integration tests for docx-templater.
//!
//! These tests exercise the public API surface end-to-end, using the
//! test fixture helpers in `tests/common/`.

mod common;

use docx_templater::docx::validate_package;
use docx_templater::package::{
    InMemoryPackageSource, PackageSource, PackageWriter, ZipPackageSource, ZipPackageWriter,
};

#[test]
fn smoke_test() {
    // Verify the crate compiles and basic types are accessible
    let _ = docx_templater::package::InMemoryPackageSource::new();
}

// ── Package layer ─────────────────────────────────────────────────────────────

#[test]
fn in_memory_source_round_trip() {
    let mut src = InMemoryPackageSource::new();
    src.add_part("[Content_Types].xml", b"<ct/>".to_vec());
    src.add_part("_rels/.rels", b"<rels/>".to_vec());
    src.add_part("word/document.xml", b"<doc/>".to_vec());

    let names = src.part_names().unwrap();
    assert_eq!(names.len(), 3);

    let doc = src.read_part("word/document.xml").unwrap().unwrap();
    assert_eq!(doc, b"<doc/>");

    assert!(src.contains_part("[Content_Types].xml").unwrap());
    assert!(!src.contains_part("word/missing.xml").unwrap());
}

#[test]
fn zip_round_trip_all_parts_preserved() {
    // Write a minimal DOCX into memory
    let cursor = std::io::Cursor::new(Vec::new());
    let mut writer = ZipPackageWriter::new(cursor);
    writer.write_part("[Content_Types].xml", b"<ct/>").unwrap();
    writer.write_part("_rels/.rels", b"<rels/>").unwrap();
    writer.write_part("word/document.xml", b"<doc/>").unwrap();
    writer.write_part("word/styles.xml", b"<styles/>").unwrap();
    let cursor = writer.finish_into_inner().unwrap();

    // Re-read it
    let src = ZipPackageSource::from_bytes(cursor.into_inner()).unwrap();
    let names = src.part_names().unwrap();
    assert_eq!(names.len(), 4);
    assert_eq!(
        src.read_part("word/document.xml").unwrap().unwrap(),
        b"<doc/>"
    );
    assert_eq!(
        src.read_part("word/styles.xml").unwrap().unwrap(),
        b"<styles/>"
    );
}

#[test]
fn zip_copy_part_preserves_content() {
    // Source
    let mut mem = InMemoryPackageSource::new();
    mem.add_part("[Content_Types].xml", b"<ct/>".to_vec());
    mem.add_part("_rels/.rels", b"<rels/>".to_vec());
    mem.add_part("word/document.xml", b"<original/>".to_vec());

    // Write via copy_part
    let cursor = std::io::Cursor::new(Vec::new());
    let mut writer = ZipPackageWriter::new(cursor);
    for name in mem.part_names().unwrap() {
        writer.copy_part(&mem, &name).unwrap();
    }
    let cursor = writer.finish_into_inner().unwrap();

    // Verify
    let src = ZipPackageSource::from_bytes(cursor.into_inner()).unwrap();
    assert_eq!(
        src.read_part("word/document.xml").unwrap().unwrap(),
        b"<original/>"
    );
}

#[test]
fn corrupt_zip_returns_error() {
    let bad_bytes = common::load_fixture("package/corrupt-zip.bin");
    let result = ZipPackageSource::from_bytes(bad_bytes);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("malformed"));
}

// ── DOCX validation ───────────────────────────────────────────────────────────

#[test]
fn validate_package_passes_for_minimal_parts() {
    let parts = vec![
        "[Content_Types].xml".to_owned(),
        "_rels/.rels".to_owned(),
        "word/document.xml".to_owned(),
    ];
    assert!(validate_package(&parts).is_ok());
}

#[test]
fn validate_package_fails_when_document_missing() {
    let parts = vec!["[Content_Types].xml".to_owned(), "_rels/.rels".to_owned()];
    let err = validate_package(&parts).unwrap_err();
    assert!(err.to_string().contains("word/document.xml"));
}

// ── Path traversal ────────────────────────────────────────────────────────────

#[test]
fn write_part_rejects_path_traversal() {
    let cursor = std::io::Cursor::new(Vec::new());
    let mut writer = ZipPackageWriter::new(cursor);
    let result = writer.write_part("../evil.xml", b"bad");
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("unsupported ZIP entry"));
}

// ── Template rendering with conditionals ─────────────────────────────────────

#[test]
fn render_if_block_with_truthy_condition() {
    use serde_json::json;

    let mut source = InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );

    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if premium %}Premium content{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    source.add_part("word/document.xml", doc_xml.to_vec());

    let template = common::template_from_source(source);
    let rendered = template.render(json!({"premium": true})).unwrap();

    // Extract document.xml from the rendered ZIP
    let doc_xml = common::extract_document_xml(&rendered);

    assert!(
        doc_xml.contains("Premium content"),
        "Should contain 'Premium content'"
    );
    assert!(!doc_xml.contains("{%"), "Should NOT contain template tags");
}

#[test]
fn render_if_block_with_falsy_condition() {
    use serde_json::json;

    let mut source = InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );

    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Keep {% if premium %}Premium content{% endif %} this</w:t></w:r></w:p></w:body></w:document>"#;
    source.add_part("word/document.xml", doc_xml.to_vec());

    let template = common::template_from_source(source);
    let rendered = template.render(json!({"premium": false})).unwrap();

    // Extract document.xml - should NOT contain the conditional content
    let doc_xml = common::extract_document_xml(&rendered);
    assert!(!doc_xml.contains("Premium content"));
    assert!(doc_xml.contains("Keep"));
    assert!(doc_xml.contains("this"));
}

#[test]
fn render_if_else_block() {
    use serde_json::json;

    let mut source = InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );

    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if vip %}VIP{% else %}Standard{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    source.add_part("word/document.xml", doc_xml.to_vec());

    let template = common::template_from_source(source);

    // Test with VIP = true
    let rendered = template.render(json!({"vip": true})).unwrap();
    let doc_xml = common::extract_document_xml(&rendered);
    assert!(doc_xml.contains("VIP"));
    assert!(!doc_xml.contains("Standard"));

    // Test with VIP = false
    let rendered = template.render(json!({"vip": false})).unwrap();
    let doc_xml = common::extract_document_xml(&rendered);
    assert!(!doc_xml.contains("VIP"));
    assert!(doc_xml.contains("Standard"));
}

#[test]
fn render_nested_conditionals() {
    use serde_json::json;

    let mut source = InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );

    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if active %}Active {% if premium %}Premium{% else %}Free{% endif %}{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    source.add_part("word/document.xml", doc_xml.to_vec());

    let template = common::template_from_source(source);

    // Active + Premium
    let rendered = template
        .render(json!({"active": true, "premium": true}))
        .unwrap();
    let doc_xml = common::extract_document_xml(&rendered);
    assert!(doc_xml.contains("Active"));
    assert!(doc_xml.contains("Premium"));

    // Active + Not Premium
    let rendered = template
        .render(json!({"active": true, "premium": false}))
        .unwrap();
    let doc_xml = common::extract_document_xml(&rendered);
    assert!(doc_xml.contains("Active"));
    assert!(doc_xml.contains("Free"));

    // Not Active
    let rendered = template
        .render(json!({"active": false, "premium": true}))
        .unwrap();
    let doc_xml = common::extract_document_xml(&rendered);
    assert!(!doc_xml.contains("Active"));
    assert!(!doc_xml.contains("Premium"));
    assert!(!doc_xml.contains("Free"));
}

#[test]
fn render_conditional_with_variable_substitution() {
    use serde_json::json;

    let mut source = InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );

    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello {% if show_name %}{{name}}{% endif %}!</w:t></w:r></w:p></w:body></w:document>"#;
    source.add_part("word/document.xml", doc_xml.to_vec());

    let template = common::template_from_source(source);

    // Show name
    let rendered = template
        .render(json!({"show_name": true, "name": "Ada"}))
        .unwrap();
    let doc_xml = common::extract_document_xml(&rendered);
    assert!(doc_xml.contains("Hello Ada!"));

    // Don't show name
    let rendered = template
        .render(json!({"show_name": false, "name": "Ada"}))
        .unwrap();
    let doc_xml = common::extract_document_xml(&rendered);
    assert!(doc_xml.contains("Hello"));
    assert!(!doc_xml.contains("Ada"));
}

// ── Multi-paragraph conditionals ─────────────────────────────────────────────
//
// In real DOCX files a user writes:
//
//   {% if user.active %}
//
//   Welcome back, {{user.name}}!
//
//   {% endif %}
//
// Word places each line in its own <w:p>.  The tag paragraphs must be removed
// entirely (not left as blank lines) and the body paragraph must survive.

/// Build a minimal InMemoryPackageSource with the given document XML.
fn make_source(doc_xml: &[u8]) -> docx_templater::package::InMemoryPackageSource {
    let mut source = docx_templater::package::InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );
    source.add_part("word/document.xml", doc_xml.to_vec());
    source
}

/// The canonical multi-paragraph template used by most tests below.
///
/// Three paragraphs:
///   0 — `{% if user.active %}`
///   1 — `Welcome back, {{user.name}}!`
///   2 — `{% endif %}`
fn multi_para_doc() -> Vec<u8> {
    br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if user.active %}</w:t></w:r></w:p><w:p><w:r><w:t>Welcome back, {{user.name}}!</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:body></w:document>"#.to_vec()
}

#[test]
fn multi_para_truthy_keeps_body_removes_tag_paragraphs() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&multi_para_doc()));
    let rendered = template
        .render(json!({"user": {"active": true, "name": "Ada"}}))
        .unwrap();
    let doc_xml = common::extract_document_xml(&rendered);

    // Body text survives with variable substituted.
    assert!(
        doc_xml.contains("Welcome back, Ada!"),
        "body text with variable should survive"
    );
    // Tag paragraphs must be gone — no template syntax anywhere.
    assert!(!doc_xml.contains("{%"), "no template tags should remain");
    assert!(
        !doc_xml.contains("%}"),
        "no template tag endings should remain"
    );
}

#[test]
fn multi_para_falsy_removes_all_three_paragraphs() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&multi_para_doc()));
    let rendered = template
        .render(json!({"user": {"active": false, "name": "Ada"}}))
        .unwrap();
    let doc_xml = common::extract_document_xml(&rendered);

    // All three paragraphs go away — nothing from the block should remain.
    assert!(
        !doc_xml.contains("Welcome back"),
        "body paragraph should be removed"
    );
    assert!(
        !doc_xml.contains("Ada"),
        "variable content should be removed"
    );
    assert!(!doc_xml.contains("{%"), "no template tags should remain");
}

#[test]
fn multi_para_else_branch_truthy_condition() {
    use serde_json::json;

    // {% if vip %}VIP paragraph{% else %}Standard paragraph{% endif %}
    // Each clause in its own <w:p>.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if vip %}</w:t></w:r></w:p><w:p><w:r><w:t>VIP content</w:t></w:r></w:p><w:p><w:r><w:t>{% else %}</w:t></w:r></w:p><w:p><w:r><w:t>Standard content</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));

    let rendered = template.render(json!({"vip": true})).unwrap();
    let result = common::extract_document_xml(&rendered);

    assert!(result.contains("VIP content"), "then-branch should survive");
    assert!(
        !result.contains("Standard content"),
        "else-branch should be removed"
    );
    assert!(!result.contains("{%"), "no template tags should remain");
}

#[test]
fn multi_para_else_branch_falsy_condition() {
    use serde_json::json;

    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if vip %}</w:t></w:r></w:p><w:p><w:r><w:t>VIP content</w:t></w:r></w:p><w:p><w:r><w:t>{% else %}</w:t></w:r></w:p><w:p><w:r><w:t>Standard content</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));

    let rendered = template.render(json!({"vip": false})).unwrap();
    let result = common::extract_document_xml(&rendered);

    assert!(
        !result.contains("VIP content"),
        "then-branch should be removed"
    );
    assert!(
        result.contains("Standard content"),
        "else-branch should survive"
    );
    assert!(!result.contains("{%"), "no template tags should remain");
}

#[test]
fn multi_para_nested_outer_true_inner_true() {
    use serde_json::json;

    // Outer: {% if active %} ... {% endif %}
    // Inside: another {% if premium %} ... {% endif %} block, also multi-para.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if active %}</w:t></w:r></w:p><w:p><w:r><w:t>{% if premium %}</w:t></w:r></w:p><w:p><w:r><w:t>Premium text</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));

    let rendered = template
        .render(json!({"active": true, "premium": true}))
        .unwrap();
    let result = common::extract_document_xml(&rendered);

    assert!(result.contains("Premium text"), "inner body should survive");
    assert!(!result.contains("{%"), "no template tags should remain");
}

#[test]
fn multi_para_nested_outer_true_inner_false() {
    use serde_json::json;

    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if active %}</w:t></w:r></w:p><w:p><w:r><w:t>{% if premium %}</w:t></w:r></w:p><w:p><w:r><w:t>Premium text</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));

    let rendered = template
        .render(json!({"active": true, "premium": false}))
        .unwrap();
    let result = common::extract_document_xml(&rendered);

    assert!(
        !result.contains("Premium text"),
        "inner body should be removed"
    );
    assert!(!result.contains("{%"), "no template tags should remain");
}

#[test]
fn multi_para_nested_outer_false() {
    use serde_json::json;

    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if active %}</w:t></w:r></w:p><w:p><w:r><w:t>{% if premium %}</w:t></w:r></w:p><w:p><w:r><w:t>Premium text</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));

    let rendered = template
        .render(json!({"active": false, "premium": true}))
        .unwrap();
    let result = common::extract_document_xml(&rendered);

    assert!(
        !result.contains("Premium text"),
        "everything should be removed"
    );
    assert!(!result.contains("{%"), "no template tags should remain");
}

// ── Phase 6 regression: single-paragraph conditionals still work ──────────────

#[test]
fn single_para_inline_conditional_regression() {
    use serde_json::json;

    // All three items in the same <w:p> — must still use BlockRemoval path.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello {% if show %}world{% endif %}!</w:t></w:r></w:p></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));

    let truthy = template.render(json!({"show": true})).unwrap();
    let result = common::extract_document_xml(&truthy);
    assert!(result.contains("Hello world!"), "truthy inline conditional");

    let falsy = template.render(json!({"show": false})).unwrap();
    let result = common::extract_document_xml(&falsy);
    assert!(result.contains("Hello !"), "falsy inline conditional");
    assert!(
        !result.contains("world"),
        "body text must be absent when false"
    );
}

// ── Paragraph loops ───────────────────────────────────────────────────────────
//
// In real DOCX files a user writes:
//
//   {% for item in items %}
//
//   {{item.name}}
//
//   {% endfor %}
//
// Word places each line in its own <w:p>.  The tag paragraphs must be removed
// and the body paragraph duplicated once per array element with variable
// substitution applied to each copy.

/// Three-paragraph loop template:
///   0 — `{% for item in items %}`
///   1 — `{{item.name}}`
///   2 — `{% endfor %}`
fn loop_para_doc() -> Vec<u8> {
    br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:body></w:document>"#.to_vec()
}

#[test]
fn loop_object_array_two_elements() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&loop_para_doc()));
    let rendered = template
        .render(json!({"items": [{"name": "Keyboard"}, {"name": "Mouse"}]}))
        .unwrap();
    let doc_xml = common::extract_document_xml(&rendered);

    assert!(doc_xml.contains("Keyboard"), "first item should appear");
    assert!(doc_xml.contains("Mouse"), "second item should appear");
    assert!(!doc_xml.contains("{%"), "no loop tags should remain");
    assert!(
        !doc_xml.contains("{{"),
        "no unresolved placeholders should remain"
    );

    // Items appear in array order.
    let pos_k = doc_xml.find("Keyboard").unwrap();
    let pos_m = doc_xml.find("Mouse").unwrap();
    assert!(pos_k < pos_m, "items must appear in array order");
}

#[test]
fn loop_empty_array_removes_all_loop_paragraphs() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&loop_para_doc()));
    let rendered = template.render(json!({"items": []})).unwrap();
    let doc_xml = common::extract_document_xml(&rendered);

    assert!(!doc_xml.contains("{%"), "no loop tags should remain");
    assert!(!doc_xml.contains("{{"), "no placeholders should remain");
    assert!(
        !doc_xml.contains("item.name"),
        "template body should be gone"
    );
}

#[test]
fn loop_single_element() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&loop_para_doc()));
    let rendered = template
        .render(json!({"items": [{"name": "Monitor"}]}))
        .unwrap();
    let doc_xml = common::extract_document_xml(&rendered);

    assert!(doc_xml.contains("Monitor"));
    assert!(!doc_xml.contains("{%"));
    assert!(!doc_xml.contains("{{"));
}

#[test]
fn loop_three_elements_all_rendered() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&loop_para_doc()));
    let rendered = template
        .render(json!({"items": [
            {"name": "Alpha"},
            {"name": "Beta"},
            {"name": "Gamma"}
        ]}))
        .unwrap();
    let doc_xml = common::extract_document_xml(&rendered);

    assert!(doc_xml.contains("Alpha"));
    assert!(doc_xml.contains("Beta"));
    assert!(doc_xml.contains("Gamma"));
    assert!(!doc_xml.contains("{%"));

    // Order preserved.
    assert!(doc_xml.find("Alpha").unwrap() < doc_xml.find("Beta").unwrap());
    assert!(doc_xml.find("Beta").unwrap() < doc_xml.find("Gamma").unwrap());
}

#[test]
fn loop_primitive_array_with_current_item() {
    use serde_json::json;

    // Template uses `{{.}}` to reference the current primitive value.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% for tag in tags %}</w:t></w:r></w:p><w:p><w:r><w:t>{{.}}</w:t></w:r></w:p><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));
    let rendered = template
        .render(json!({"tags": ["rust", "docx", "templating"]}))
        .unwrap();
    let doc_xml_out = common::extract_document_xml(&rendered);

    assert!(doc_xml_out.contains("rust"));
    assert!(doc_xml_out.contains("docx"));
    assert!(doc_xml_out.contains("templating"));
    assert!(!doc_xml_out.contains("{%"));
}

#[test]
fn loop_non_iterable_returns_error() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&loop_para_doc()));
    let result = template.render(json!({"items": "not an array"}));
    assert!(
        result.is_err(),
        "non-array iterable should produce an error"
    );
}

#[test]
fn loop_missing_iterable_treated_as_empty() {
    use serde_json::json;

    // Missing key: treated as empty array — loop body removed, no error.
    let template = common::template_from_source(make_source(&loop_para_doc()));
    let rendered = template.render(json!({})).unwrap();
    let doc_xml = common::extract_document_xml(&rendered);

    assert!(!doc_xml.contains("{%"));
    assert!(!doc_xml.contains("{{"));
}

#[test]
fn loop_variable_substitution_inside_body() {
    use serde_json::json;

    // Body has two variables: item.name and item.qty.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p><w:p><w:r><w:t>{{item.name}} x{{item.qty}}</w:t></w:r></w:p><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));
    let rendered = template
        .render(json!({"items": [
            {"name": "Pen", "qty": 3},
            {"name": "Pad", "qty": 1}
        ]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Pen x3"));
    assert!(out.contains("Pad x1"));
    assert!(!out.contains("{%"));
    assert!(!out.contains("{{"));
}

#[test]
fn loop_preserves_surrounding_paragraphs() {
    use serde_json::json;

    // Document: header | {% for %} | body | {% endfor %} | footer
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Header</w:t></w:r></w:p><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p><w:p><w:r><w:t>Footer</w:t></w:r></w:p></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));
    let rendered = template
        .render(json!({"items": [{"name": "Item1"}, {"name": "Item2"}]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Header"), "header paragraph must survive");
    assert!(out.contains("Footer"), "footer paragraph must survive");
    assert!(out.contains("Item1"));
    assert!(out.contains("Item2"));

    // Order: Header → Item1 → Item2 → Footer.
    let h = out.find("Header").unwrap();
    let i1 = out.find("Item1").unwrap();
    let i2 = out.find("Item2").unwrap();
    let f = out.find("Footer").unwrap();
    assert!(
        h < i1 && i1 < i2 && i2 < f,
        "document order must be preserved"
    );
}

// ── Phase 7 regression: Phase 5/6 features still work after loop pipeline ─────

#[test]
fn variable_replacement_regression_after_loop_pipeline() {
    use serde_json::json;

    // A plain variable template — no loop — must still render correctly after
    // the loop expansion step was added to part_renderer.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello {{name}}!</w:t></w:r></w:p></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));
    let rendered = template.render(json!({"name": "Ada"})).unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Hello Ada!"));
}
