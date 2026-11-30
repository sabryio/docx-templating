//! Table-layout regression tests.
//!
//! These cover the structural guarantees that make the rendered DOCX open in
//! Word without being "repaired" (which is what users see as lost table
//! layout): table properties, grid and cell widths survive rendering, every
//! cell keeps a block-level child, and operations that follow a loop are still
//! applied to the right place.

mod common;

use docx_templating::package::InMemoryPackageSource;
use serde_json::json;

/// Build a minimal in-memory package around the given `document.xml`.
fn make_source(document_xml: &[u8]) -> InMemoryPackageSource {
    let mut source = InMemoryPackageSource::new();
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

/// Render a document and return the resulting `word/document.xml`.
fn render(document_xml: &[u8], context: serde_json::Value) -> String {
    let template = common::template_from_document_xml(document_xml).expect("template must load");
    let rendered = template.render(context).expect("render must succeed");
    let xml = common::extract_document_xml(&rendered);
    // Reloading the output proves the rendered package and XML are well formed.
    docx_templating::Template::from_bytes(rendered.as_bytes().to_vec())
        .expect("rendered document must load");
    xml
}

/// A table with full layout metadata: style, width, fixed layout, borders,
/// a two-column grid, and per-cell widths. The first cell's only paragraph is
/// wrapped in a conditional so hiding it empties the cell.
fn layout_table_document() -> Vec<u8> {
    br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:tbl>
      <w:tblPr>
        <w:tblStyle w:val="TableGrid"/>
        <w:tblW w:w="5000" w:type="dxa"/>
        <w:tblLayout w:type="fixed"/>
        <w:tblBorders>
          <w:top w:val="single" w:sz="4" w:color="000000"/>
        </w:tblBorders>
      </w:tblPr>
      <w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="2000"/></w:tblGrid>
      <w:tr>
        <w:trPr><w:tblHeader/></w:trPr>
        <w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>Item</w:t></w:r></w:p></w:tc>
        <w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>Qty</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr>
        <w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>{% if show_note %}Note{% endif %}</w:t></w:r></w:p></w:tc>
        <w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
    <w:p><w:r><w:t>After</w:t></w:r></w:p>
  </w:body>
</w:document>"#
        .to_vec()
}

/// A header row plus a loop over rows, with widths on every row.
fn row_loop_document() -> Vec<u8> {
    br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:tbl>
      <w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblLayout w:type="fixed"/></w:tblPr>
      <w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="2000"/></w:tblGrid>
      <w:tr>
        <w:trPr><w:tblHeader/></w:trPr>
        <w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>Item</w:t></w:r></w:p></w:tc>
        <w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>Qty</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr>
        <w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p></w:tc>
        <w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>{{item.qty}}</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr>
    </w:tbl>
    <w:p><w:r><w:t>Tail: {{tail}}</w:t></w:r></w:p>
  </w:body>
</w:document>"#
        .to_vec()
}

// ── Table structure survives rendering ───────────────────────────────────────

#[test]
fn conditional_that_empties_a_cell_keeps_the_cell_valid() {
    let xml = render(&layout_table_document(), json!({"show_note": false}));

    // The hidden cell must still contain a block-level element; `<w:tc></w:tc>`
    // makes Word rewrite (and mangle) the table on open.
    assert!(
        !xml.contains("<w:tc></w:tc>"),
        "an emptied cell must not be left without a paragraph: {xml}"
    );
    assert!(
        xml.contains("<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr><w:p/></w:tc>"),
        "the emptied cell keeps its width and gains an empty paragraph: {xml}"
    );
    assert!(
        !xml.contains("Note"),
        "the conditional body must be gone: {xml}"
    );
}

#[test]
fn table_properties_and_grid_survive_a_conditional() {
    let xml = render(&layout_table_document(), json!({"show_note": true}));

    assert_eq!(xml.matches("<w:tblStyle w:val=\"TableGrid\"/>").count(), 1);
    assert_eq!(xml.matches("<w:tblLayout w:type=\"fixed\"/>").count(), 1);
    assert_eq!(
        xml.matches("<w:tblW w:w=\"5000\" w:type=\"dxa\"/>").count(),
        1
    );
    assert_eq!(xml.matches("<w:tblBorders>").count(), 1);
    assert_eq!(xml.matches("<w:gridCol").count(), 2);
    assert_eq!(xml.matches("<w:tblHeader/>").count(), 1);
    // 2 rows × 2 cells, each with its own width.
    assert_eq!(xml.matches("<w:tc>").count(), 4, "got: {xml}");
    assert_eq!(xml.matches("w:tcW").count(), 4, "got: {xml}");
    assert!(xml.contains("Note"));
}

#[test]
fn row_loop_preserves_layout_for_every_generated_row() {
    let xml = render(
        &row_loop_document(),
        json!({
            "items": [
                {"name": "Keyboard", "qty": "1"},
                {"name": "Mouse", "qty": "2"}
            ],
            "tail": "END"
        }),
    );

    assert_eq!(xml.matches("<w:tblStyle w:val=\"TableGrid\"/>").count(), 1);
    assert_eq!(xml.matches("<w:tblLayout w:type=\"fixed\"/>").count(), 1);
    assert_eq!(xml.matches("<w:gridCol").count(), 2);
    assert_eq!(xml.matches("<w:tblHeader/>").count(), 1);

    // header + two body rows
    assert_eq!(xml.matches("<w:tr>").count(), 3, "got: {xml}");
    // every row keeps both of its cells and their widths
    assert_eq!(xml.matches("<w:tc>").count(), 6, "got: {xml}");
    assert_eq!(xml.matches("w:tcW").count(), 6, "got: {xml}");

    assert!(xml.contains("Keyboard"));
    assert!(xml.contains("Mouse"));
    assert!(!xml.contains("{%"), "no loop tags may remain: {xml}");
}

#[test]
fn loop_that_empties_every_row_leaves_a_valid_table() {
    let xml = render(&row_loop_document(), json!({"items": [], "tail": "END"}));

    // Header row survives; the table itself is intentionally kept.
    assert_eq!(xml.matches("<w:tr>").count(), 1, "got: {xml}");
    assert_eq!(xml.matches("<w:tc>").count(), 2, "got: {xml}");
    assert!(!xml.contains("{%"), "no loop tags may remain: {xml}");
    assert!(!xml.contains("{{item"), "no placeholders may remain: {xml}");
}

// ── Operations after a loop still target the right place ─────────────────────

#[test]
fn variable_after_a_paragraph_loop_is_substituted() {
    let doc =
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Tail: {{tail}}</w:t></w:r></w:p>
  </w:body>
</w:document>"#;

    let xml = render(
        doc,
        json!({"items": [{"name": "A"}, {"name": "B"}], "tail": "END"}),
    );

    assert!(xml.contains("Tail: END"), "got: {xml}");
    assert!(xml.contains(">A<") && xml.contains(">B<"), "got: {xml}");
}

#[test]
fn variable_after_a_row_loop_is_substituted() {
    let xml = render(
        &row_loop_document(),
        json!({"items": [{"name": "A", "qty": "1"}], "tail": "END"}),
    );

    assert!(xml.contains("Tail: END"), "got: {xml}");
}

#[test]
fn conditional_after_a_loop_removes_only_its_own_paragraphs() {
    let doc =
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% if show %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>SECRET</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Tail: {{tail}}</w:t></w:r></w:p>
  </w:body>
</w:document>"#;

    let xml = render(
        doc,
        json!({"items": [{"name": "A"}, {"name": "B"}], "show": false, "tail": "END"}),
    );

    assert!(!xml.contains("SECRET"), "hidden branch must be gone: {xml}");
    assert!(!xml.contains("{%"), "no tags may remain: {xml}");
    assert!(
        xml.contains("Tail: END"),
        "trailing content must survive: {xml}"
    );
    assert!(xml.contains(">A<") && xml.contains(">B<"), "got: {xml}");
}

#[test]
fn two_loops_in_one_document_render_independently() {
    let doc =
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% for a in first %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>F:{{a}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% for b in second %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>S:{{b}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
  </w:body>
</w:document>"#;

    let xml = render(doc, json!({"first": ["1", "2", "3"], "second": ["x", "y"]}));

    for expected in ["F:1", "F:2", "F:3", "S:x", "S:y"] {
        assert!(xml.contains(expected), "missing {expected}: {xml}");
    }
    assert!(!xml.contains("{%"), "no tags may remain: {xml}");
}

#[test]
fn two_row_loops_in_one_table_render_independently() {
    // The second expansion's row indices must account for the rows the first
    // one added, otherwise it clones the wrong rows.
    let doc =
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:tbl>
      <w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
      <w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>
      <w:tr><w:tc><w:p><w:r><w:t>{% for a in first %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>F:{{a}}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% for b in second %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>S:{{b}}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr>
    </w:tbl>
  </w:body>
</w:document>"#;

    let xml = render(doc, json!({"first": ["1", "2"], "second": ["x", "y"]}));

    for expected in ["F:1", "F:2", "S:x", "S:y"] {
        assert!(xml.contains(expected), "missing {expected}: {xml}");
    }
    assert!(!xml.contains("{%"), "no tags may remain: {xml}");
    assert_eq!(xml.matches("<w:tr>").count(), 4, "got: {xml}");
}

#[test]
fn inline_conditional_after_removed_paragraphs_targets_the_right_text() {
    // Paragraph removals delete text before the inline conditional's range, so
    // the block removal must be shifted or it erases the wrong characters.
    let doc =
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% if hide %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>GONE</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Keep {% if show %}MAYBE {% endif %}tail</w:t></w:r></w:p>
  </w:body>
</w:document>"#;

    let xml = render(doc, json!({"hide": false, "show": false}));

    assert!(!xml.contains("GONE"), "removed block must be gone: {xml}");
    assert!(!xml.contains("MAYBE"), "hidden branch must be gone: {xml}");
    assert!(!xml.contains("{%"), "no tags may remain: {xml}");
    assert!(
        xml.contains("Keep tail"),
        "surrounding text must survive intact: {xml}"
    );
}

// ── Unsupported placements fail loudly, not silently ─────────────────────────

#[test]
fn loop_wrapping_a_whole_table_reports_a_clear_error() {
    let doc =
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p>
    <w:tbl>
      <w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>{{item.qty}}</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
  </w:body>
</w:document>"#;

    let error = docx_templating::Template::from_source(make_source(doc))
        .expect_err("looping a whole table must be rejected at load");

    assert!(
        matches!(
            error,
            docx_templating::Error::Placement(docx_templating::BindingError::LoopWrapsTable { .. })
        ),
        "expected a typed loop wraps table error, got: {error:?}"
    );
    let message = error.to_string();
    assert!(
        message.contains("table row"),
        "the error should explain the table-row requirement, got: {message}"
    );
}
