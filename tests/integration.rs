//! Integration tests for docx-templating.
//!
//! These tests exercise the public API surface end-to-end, using the
//! test fixture helpers in `tests/common/`.

mod common;

use docx_templating::docx::validate_package;
use docx_templating::package::{
    InMemoryPackageSource, PackageSource, PackageWriter, ZipPackageSource, ZipPackageWriter,
};

#[test]
fn smoke_test() {
    // Verify the crate compiles and basic types are accessible
    let _ = docx_templating::package::InMemoryPackageSource::new();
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
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("unsupported ZIP entry")
    );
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
fn make_source(doc_xml: &[u8]) -> docx_templating::package::InMemoryPackageSource {
    let mut source = docx_templating::package::InMemoryPackageSource::new();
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

// ── Loop placement: tags must own their paragraph/row ────────────────────────
//
// The renderer deletes tag containers whole, so a tag that shares its
// paragraph with other text cannot be handled. Such templates used to render
// with `{% for %}` / `{% endfor %}` left in the output (and, when only one tag
// was shared, with the body duplicated next to a leftover tag). They must fail
// with an actionable error instead.

/// One paragraph holding the whole loop: `Tags: {% for %}[{{.}}]{% endfor %}.`
fn inline_loop_doc() -> Vec<u8> {
    br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Tags: {% for t in tags %}[{{.}}]{% endfor %}.</w:t></w:r></w:p></w:body></w:document>"#.to_vec()
}

/// Opening tag shares its paragraph with the text `Items: `.
fn mixed_open_tag_doc() -> Vec<u8> {
    br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Items: {% for t in tags %}</w:t></w:r></w:p><w:p><w:r><w:t>{{.}}</w:t></w:r></w:p><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:body></w:document>"#.to_vec()
}

#[test]
fn inline_loop_reports_unsupported_placement() {
    let error = docx_templating::Template::from_source(make_source(&inline_loop_doc()))
        .expect_err("an inline loop outside a table row must be rejected at load");

    assert!(
        matches!(
            error,
            docx_templating::Error::Placement(
                docx_templating::BindingError::UnsupportedInlineLoop { .. }
            )
        ),
        "expected a typed unsupported inline loop error, got: {error:?}"
    );
    let message = error.to_string();
    assert!(
        message.contains("paragraph"),
        "the error should say where the tag sits, got: {message}"
    );
    assert!(
        message.contains("outside a table row"),
        "the error should name the unsupported placement, got: {message}"
    );
}

#[test]
fn inline_loop_with_empty_array_is_rejected_at_load() {
    // The placement is invalid regardless of the data, so the empty array
    // cannot bypass validation and leave tag text behind.
    let error = docx_templating::Template::from_source(make_source(&inline_loop_doc()))
        .expect_err("an inline loop outside a table row must be rejected at load");

    assert!(
        matches!(
            error,
            docx_templating::Error::Placement(
                docx_templating::BindingError::UnsupportedInlineLoop { .. }
            )
        ),
        "expected a typed unsupported inline loop error, got: {error:?}"
    );
}

#[test]
fn loop_tag_sharing_a_paragraph_with_text_reports_unsupported_placement() {
    let error = docx_templating::Template::from_source(make_source(&mixed_open_tag_doc()))
        .expect_err("a tag sharing its paragraph must be rejected at load");

    assert!(
        matches!(
            error,
            docx_templating::Error::Placement(
                docx_templating::BindingError::TagSharesContainer { .. }
            )
        ),
        "expected a typed tag shares container error, got: {error:?}"
    );
    assert!(error.to_string().contains("paragraph"), "got: {error}");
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

// ── Table-row loops ───────────────────────────────────────────────────────────
//
// Template structure (multi-row range):
//
//   row 0: <w:tr> {% for item in items %} </w:tr>
//   row 1: <w:tr> {{item.sku}} | {{item.qty}} </w:tr>   ← body row
//   row 2: <w:tr> {% endfor %} </w:tr>
//
// The tag rows are removed and the body row is cloned once per array element.

/// Table with three rows: for-tag | body | endfor-tag.
fn table_row_doc() -> Vec<u8> {
    br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#.to_vec()
}

#[test]
fn table_loop_two_items() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&table_row_doc()));
    let rendered = template
        .render(json!({"items": [{"name": "Keyboard"}, {"name": "Mouse"}]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Keyboard"), "first item must appear");
    assert!(out.contains("Mouse"), "second item must appear");
    assert!(!out.contains("{%"), "loop tags must be removed");
    assert!(!out.contains("{{"), "placeholders must be resolved");
    assert!(
        out.find("Keyboard").unwrap() < out.find("Mouse").unwrap(),
        "items must be in array order"
    );
}

#[test]
fn table_loop_single_item() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&table_row_doc()));
    let rendered = template
        .render(json!({"items": [{"name": "Monitor"}]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Monitor"));
    assert!(!out.contains("{%"));
    assert!(!out.contains("{{"));
}

#[test]
fn table_loop_three_items_preserves_order() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&table_row_doc()));
    let rendered = template
        .render(json!({"items": [
            {"name": "Alpha"},
            {"name": "Beta"},
            {"name": "Gamma"}
        ]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Alpha"));
    assert!(out.contains("Beta"));
    assert!(out.contains("Gamma"));
    assert!(out.find("Alpha").unwrap() < out.find("Beta").unwrap());
    assert!(out.find("Beta").unwrap() < out.find("Gamma").unwrap());
    assert!(!out.contains("{%"));
}

#[test]
fn table_loop_empty_array_removes_template_rows() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&table_row_doc()));
    let rendered = template.render(json!({"items": []})).unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(!out.contains("{%"), "loop tags must be removed");
    assert!(!out.contains("{{"), "placeholders must be removed");
    assert!(!out.contains("item.name"), "body template must be gone");
    // Table wrapper must still be present — the table itself is not removed.
    assert!(
        out.contains("w:tbl") || out.contains("<w:tbl"),
        "table structure must survive"
    );
}

#[test]
fn table_loop_missing_iterable_treated_as_empty() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&table_row_doc()));
    let rendered = template.render(json!({})).unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(!out.contains("{%"));
    assert!(!out.contains("{{"));
}

#[test]
fn table_loop_non_iterable_returns_error() {
    use serde_json::json;

    let template = common::template_from_source(make_source(&table_row_doc()));
    let result = template.render(json!({"items": "not an array"}));
    assert!(result.is_err(), "non-array value must produce an error");
}

#[test]
fn table_loop_multiple_variables_per_body_row() {
    use serde_json::json;

    // Body row has two cells with separate variables.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{{item.sku}}</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>{{item.qty}}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));
    let rendered = template
        .render(json!({"items": [
            {"sku": "A1", "qty": 2},
            {"sku": "B2", "qty": 5}
        ]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("A1"));
    assert!(out.contains("2"));
    assert!(out.contains("B2"));
    assert!(out.contains("5"));
    assert!(!out.contains("{%"));
    assert!(!out.contains("{{"));
}

#[test]
fn table_loop_preserves_surrounding_rows() {
    use serde_json::json;

    // Table: header row | for-tag row | body row | endfor row | footer row
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>Header</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>Footer</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));
    let rendered = template
        .render(json!({"items": [{"name": "Item1"}, {"name": "Item2"}]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Header"), "header row must survive");
    assert!(out.contains("Footer"), "footer row must survive");
    assert!(out.contains("Item1"));
    assert!(out.contains("Item2"));
    assert!(!out.contains("{%"));

    // Order: Header → Item1 → Item2 → Footer
    let h = out.find("Header").unwrap();
    let i1 = out.find("Item1").unwrap();
    let i2 = out.find("Item2").unwrap();
    let f = out.find("Footer").unwrap();
    assert!(
        h < i1 && i1 < i2 && i2 < f,
        "document order must be preserved"
    );
}

#[test]
fn table_loop_multi_row_range() {
    use serde_json::json;

    // Multi-row range: for-tag and endfor each in their own row, two body rows.
    //   row 0: {% for item in items %}
    //   row 1: {{item.name}}
    //   row 2: {{item.desc}}
    //   row 3: {% endfor %}
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{{item.desc}}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));
    let rendered = template
        .render(json!({"items": [
            {"name": "Pen", "desc": "Blue ink"},
            {"name": "Pad", "desc": "A4 size"}
        ]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Pen"));
    assert!(out.contains("Blue ink"));
    assert!(out.contains("Pad"));
    assert!(out.contains("A4 size"));
    assert!(!out.contains("{%"));
    assert!(!out.contains("{{"));

    // Each item's name appears before its desc and before the next item.
    let pen = out.find("Pen").unwrap();
    let blue = out.find("Blue ink").unwrap();
    let pad = out.find("Pad").unwrap();
    let a4 = out.find("A4 size").unwrap();
    assert!(pen < blue, "name before desc for first item");
    assert!(blue < pad, "first item before second item");
    assert!(pad < a4, "name before desc for second item");
}

#[test]
fn table_loop_conditional_inside_body_cell() {
    use serde_json::json;

    // Nested block: {% if item.active %} inside a loop body cell.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{{item.name}}{% if item.active %} (active){% endif %}</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));
    let rendered = template
        .render(json!({"items": [
            {"name": "Alice", "active": true},
            {"name": "Bob",   "active": false}
        ]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Alice"), "Alice must appear");
    assert!(
        out.contains("(active)"),
        "active marker must appear for Alice"
    );
    assert!(out.contains("Bob"), "Bob must appear");
    assert!(!out.contains("{%"), "no template tags should remain");

    // The (active) label should not appear after Bob.
    let bob_pos = out.find("Bob").unwrap();
    // There should be only one occurrence of "(active)" and it's before Bob.
    let active_pos = out.find("(active)").unwrap();
    assert!(
        active_pos < bob_pos,
        "(active) must belong to Alice, not Bob"
    );
}

// ── Phase 5–7 regression after Phase 8 pipeline changes ──────────────────────

#[test]
fn paragraph_loop_regression_after_row_pipeline() {
    use serde_json::json;

    // A plain paragraph loop (no table) must still work correctly after the
    // row loop expansion step was added to part_renderer Step 0.
    let template = common::template_from_source(make_source(&loop_para_doc()));
    let rendered = template
        .render(json!({"items": [{"name": "X"}, {"name": "Y"}]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("X"));
    assert!(out.contains("Y"));
    assert!(!out.contains("{%"));
}

#[test]
fn conditional_regression_after_row_pipeline() {
    use serde_json::json;

    // A paragraph-level conditional (no table) must still work after the
    // row removal step was added to part_renderer Step 1.
    let template = common::template_from_source(make_source(&multi_para_doc()));
    let rendered = template
        .render(json!({"user": {"active": true, "name": "Grace"}}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Welcome back, Grace!"));
    assert!(!out.contains("{%"));
}

#[test]
fn table_loop_same_row_case() {
    use serde_json::json;

    // Same-row: {% for %} and {% endfor %} markers and body variable are all
    // inside a single <w:tr>.  The entire row is the cloning unit; tag text
    // must be stripped from each copy and the variable substituted.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}{{item.name}}{% endfor %}</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
    let template = common::template_from_source(make_source(doc_xml));
    let rendered = template
        .render(json!({"items": [{"name": "Pen"}, {"name": "Pad"}]}))
        .unwrap();
    let out = common::extract_document_xml(&rendered);

    assert!(out.contains("Pen"), "first item must appear");
    assert!(out.contains("Pad"), "second item must appear");
    assert!(!out.contains("{% for"), "for tag must be removed");
    assert!(!out.contains("{% endfor"), "endfor tag must be removed");
    assert!(!out.contains("{{"), "no unresolved placeholders");
}
