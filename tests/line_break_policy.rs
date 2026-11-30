//! Integration tests for LineBreakPolicy.
//!
//! Exercises both policies end-to-end through the public `Template::render`
//! API, verifying the emitted XML structure as well as edge cases that the
//! unit tests cannot reach (multi-variable paragraphs, values adjacent to
//! literal text, interaction with conditionals and loops, XML escaping).

mod common;

use docx_templating::{LineBreakPolicy, MissingValuePolicy, TemplateOptions};
use serde_json::json;

// ── Helpers ───────────────────────────────────────────────────────────────────

/// Build a minimal InMemoryPackageSource containing `doc_xml` as the document.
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

/// Build a template from a raw document XML snippet with the given options.
fn template_with_opts(
    doc_xml: &[u8],
    opts: TemplateOptions,
) -> docx_templating::Template<docx_templating::package::InMemoryPackageSource> {
    docx_templating::Template::from_source(make_source(doc_xml))
        .expect("template parse failed")
        .with_options(opts)
}

/// Convenience: template with InsertWordBreak policy (the default).
fn template_word_break(
    doc_xml: &[u8],
) -> docx_templating::Template<docx_templating::package::InMemoryPackageSource> {
    template_with_opts(
        doc_xml,
        TemplateOptions::default().line_break_policy(LineBreakPolicy::InsertWordBreak),
    )
}

/// Convenience: template with SplitParagraph policy.
fn template_split(
    doc_xml: &[u8],
) -> docx_templating::Template<docx_templating::package::InMemoryPackageSource> {
    template_with_opts(
        doc_xml,
        TemplateOptions::default().line_break_policy(LineBreakPolicy::SplitParagraph),
    )
}

// ── Default policy is InsertWordBreak ─────────────────────────────────────────

#[test]
fn default_policy_is_insert_word_break() {
    // Verify TemplateOptions::default() uses InsertWordBreak without
    // explicitly setting it.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{value}}</w:t></w:r></w:p></w:body></w:document>"#;
    let template = docx_templating::Template::from_source(make_source(doc_xml)).unwrap();
    let rendered = template.render(json!({"value": "line1\nline2"})).unwrap();
    let xml = common::extract_document_xml(&rendered);

    // Default must emit <w:br/>, not split into two <w:p>.
    assert!(xml.contains("w:br"), "default policy must emit <w:br/>");
    assert_eq!(xml.matches("<w:p").count(), 1, "must stay one paragraph");
}

// ── InsertWordBreak — basic cases ─────────────────────────────────────────────

#[test]
fn insert_word_break_two_lines() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{value}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"value": "first\nsecond"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("first"), "first segment must appear");
    assert!(xml.contains("second"), "second segment must appear");
    assert!(
        xml.contains(r#"w:type="textWrapping""#),
        "must emit textWrapping break"
    );
    // One paragraph — InsertWordBreak never adds new <w:p>.
    assert_eq!(xml.matches("<w:p").count(), 1);
    // Exactly one <w:br/> for two segments.
    assert_eq!(
        xml.matches("w:br").count(),
        1,
        "exactly one break for two segments"
    );
}

#[test]
fn insert_word_break_three_lines() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"v": "a\nb\nc"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("a") && xml.contains("b") && xml.contains("c"));
    assert_eq!(xml.matches("w:br").count(), 2, "two breaks for three lines");
    assert_eq!(xml.matches("<w:p").count(), 1);
}

#[test]
fn insert_word_break_crlf_normalised() {
    // \r\n should be treated identically to \n.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"v": "line1\r\nline2"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("line1") && xml.contains("line2"));
    assert_eq!(xml.matches("w:br").count(), 1, "CRLF counts as one break");
    // No literal \r or \n should appear inside <w:t>.
    assert!(!xml.contains("\r\n"), "CRLF must not appear in output");
}

#[test]
fn insert_word_break_no_newline_no_br_emitted() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{name}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"name": "Ada Lovelace"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("Ada Lovelace"));
    assert!(!xml.contains("w:br"), "no break for single-line value");
}

#[test]
fn insert_word_break_empty_segment_between_two_newlines() {
    // "a\n\nb" has three segments: "a", "", "b" — two breaks.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"v": "a\n\nb"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("a") && xml.contains("b"));
    assert_eq!(
        xml.matches("w:br").count(),
        2,
        "two breaks for three segments"
    );
    assert_eq!(xml.matches("<w:p").count(), 1, "still one paragraph");
}

#[test]
fn insert_word_break_value_only_newlines() {
    // A value that is purely newlines produces empty segments with breaks.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"v": "\n\n"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    // Three segments ("", "", "") → two breaks, no error.
    assert_eq!(xml.matches("w:br").count(), 2);
    assert_eq!(xml.matches("<w:p").count(), 1);
}

// ── InsertWordBreak — adjacent text ──────────────────────────────────────────

#[test]
fn insert_word_break_with_surrounding_literal_text() {
    // The placeholder is mid-paragraph next to literal text in the same run.
    // "Hello {{value}}!" — all in one <w:t>.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello {{value}}!</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"value": "line1\nline2"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(
        xml.contains("Hello line1"),
        "prefix must precede first segment"
    );
    assert!(xml.contains("line2!"), "suffix must follow last segment");
    assert!(xml.contains("w:br"), "break must be present");
    assert_eq!(xml.matches("<w:p").count(), 1);
}

// ── InsertWordBreak — XML escaping ───────────────────────────────────────────

#[test]
fn insert_word_break_xml_escaping_preserved_across_segments() {
    // Each segment containing special characters must be properly escaped.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"v": "<bold>\nAda & Co"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(
        xml.contains("&lt;bold&gt;"),
        "first segment must be XML-escaped"
    );
    assert!(
        xml.contains("Ada &amp; Co"),
        "second segment must be XML-escaped"
    );
    assert!(xml.contains("w:br"));
    // No raw < or & that would make the XML malformed.
    assert!(
        !xml.contains("<bold>"),
        "unescaped angle bracket must not appear"
    );
}

// ── InsertWordBreak — multiple variables in one paragraph ────────────────────

#[test]
fn insert_word_break_multiple_variables_same_paragraph() {
    // Two variables in the same paragraph: only the multi-line one gets breaks.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{a}} and {{b}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"a": "x\ny", "b": "plain"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("x") && xml.contains("y"));
    assert!(xml.contains("plain"));
    assert_eq!(
        xml.matches("w:br").count(),
        1,
        "one break for the multiline variable"
    );
    assert_eq!(xml.matches("<w:p").count(), 1);
}

// ── InsertWordBreak — interaction with conditionals ──────────────────────────

#[test]
fn insert_word_break_inside_truthy_conditional() {
    // Variable inside a truthy {% if %} block; value contains \n.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if show %}{{value}}{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"show": true, "value": "line1\nline2"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("line1") && xml.contains("line2"));
    assert!(xml.contains("w:br"));
    assert!(!xml.contains("{%"), "template tags must be removed");
}

#[test]
fn insert_word_break_inside_falsy_conditional_not_rendered() {
    // When condition is false, neither the value nor any <w:br/> should appear.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if show %}{{value}}{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"show": false, "value": "line1\nline2"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(
        !xml.contains("line1"),
        "value must not appear when condition is false"
    );
    assert!(!xml.contains("w:br"), "no break when condition is false");
}

// ── InsertWordBreak — interaction with loops ─────────────────────────────────

#[test]
fn insert_word_break_inside_loop_body() {
    // Each loop iteration has a multi-line value; each copy must get its own breaks.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p><w:p><w:r><w:t>{{item.note}}</w:t></w:r></w:p><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"items": [
            {"note": "A1\nA2"},
            {"note": "B1\nB2"}
        ]}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("A1") && xml.contains("A2"));
    assert!(xml.contains("B1") && xml.contains("B2"));
    // Two iterations × one break each = two breaks total.
    assert_eq!(xml.matches("w:br").count(), 2, "one break per iteration");
    assert!(!xml.contains("{%"));
}

// ── SplitParagraph — basic cases ─────────────────────────────────────────────

#[test]
fn split_paragraph_two_lines() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{value}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"value": "first\nsecond"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("first"), "first segment must appear");
    assert!(xml.contains("second"), "second segment must appear");
    // Two separate paragraphs — no <w:br/>.
    assert_eq!(
        xml.matches("<w:p").count(),
        2,
        "must produce two paragraphs"
    );
    assert!(
        !xml.contains("w:br"),
        "SplitParagraph must not emit <w:br/>"
    );
}

#[test]
fn split_paragraph_three_lines() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"v": "x\ny\nz"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert_eq!(xml.matches("<w:p").count(), 3);
    assert!(xml.contains("x") && xml.contains("y") && xml.contains("z"));
    assert!(!xml.contains("w:br"));
}

#[test]
fn split_paragraph_crlf_normalised() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"v": "line1\r\nline2"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert_eq!(xml.matches("<w:p").count(), 2, "CRLF counts as one split");
    assert!(xml.contains("line1") && xml.contains("line2"));
    assert!(!xml.contains("\r\n"), "CRLF must not appear in output");
}

#[test]
fn split_paragraph_no_newline_stays_one_paragraph() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{name}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"name": "Ada"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("Ada"));
    assert_eq!(xml.matches("<w:p").count(), 1, "no split when no newline");
    assert!(!xml.contains("w:br"));
}

#[test]
fn split_paragraph_empty_segment_produces_empty_paragraph() {
    // "a\n\nb" → three segments → three paragraphs, middle one empty.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"v": "a\n\nb"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert_eq!(
        xml.matches("<w:p").count(),
        3,
        "three segments → three paragraphs"
    );
    assert!(xml.contains("a") && xml.contains("b"));
}

// ── SplitParagraph — surrounding structure preserved ─────────────────────────

#[test]
fn split_paragraph_surrounding_paragraphs_preserved() {
    // intro | {{value}} | outro — only the middle paragraph splits.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>intro</w:t></w:r></w:p><w:p><w:r><w:t>{{value}}</w:t></w:r></w:p><w:p><w:r><w:t>outro</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"value": "A\nB"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    // intro + A + B + outro = 4 paragraphs.
    assert_eq!(xml.matches("<w:p").count(), 4);
    assert!(xml.contains("intro"), "preceding paragraph must survive");
    assert!(xml.contains("outro"), "following paragraph must survive");
    assert!(xml.contains("A") && xml.contains("B"));

    // Document order: intro → A → B → outro.
    let intro = xml.find("intro").unwrap();
    let a = xml.find(">A<").unwrap();
    let b = xml.find(">B<").unwrap();
    let outro = xml.find("outro").unwrap();
    assert!(
        intro < a && a < b && b < outro,
        "document order must be preserved"
    );
}

#[test]
fn split_paragraph_multiple_variables_only_multiline_splits() {
    // First variable is plain; second is multiline. Total paragraphs = 1 + (3-1) = 3.
    // But since both variables are in the same paragraph, the paragraph is split
    // by the multiline variable only — the result has 3 paragraphs.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{a}} - {{b}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"a": "plain", "b": "X\nY\nZ"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    // The paragraph containing {{b}} splits into 3 pieces.
    assert_eq!(xml.matches("<w:p").count(), 3);
    assert!(xml.contains("plain"));
    assert!(xml.contains("X") && xml.contains("Y") && xml.contains("Z"));
}

// ── SplitParagraph — XML escaping ────────────────────────────────────────────

#[test]
fn split_paragraph_xml_escaping_per_segment() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"v": "<tag>\nAda & Co"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(
        xml.contains("&lt;tag&gt;"),
        "first segment must be XML-escaped"
    );
    assert!(
        xml.contains("Ada &amp; Co"),
        "second segment must be XML-escaped"
    );
    assert_eq!(xml.matches("<w:p").count(), 2);
    // Output must be well-formed XML — no raw < or unescaped &.
    assert!(
        !xml.contains("<tag>"),
        "unescaped angle bracket must not appear"
    );
}

// ── SplitParagraph — interaction with conditionals ───────────────────────────

#[test]
fn split_paragraph_inside_truthy_conditional() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if show %}{{value}}{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"show": true, "value": "line1\nline2"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("line1") && xml.contains("line2"));
    // The conditional tag text is removed; the paragraph splits around the value.
    assert!(!xml.contains("{%"), "template tags must be removed");
}

#[test]
fn split_paragraph_inside_falsy_conditional_no_output() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% if show %}{{value}}{% endif %}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"show": false, "value": "line1\nline2"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(
        !xml.contains("line1"),
        "value must not appear when condition false"
    );
    assert!(!xml.contains("w:br"), "no breaks when condition false");
}

// ── SplitParagraph — interaction with loops ───────────────────────────────────

#[test]
fn split_paragraph_inside_loop_body() {
    // Each iteration produces a multi-line value that splits its paragraph.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p><w:p><w:r><w:t>{{item.note}}</w:t></w:r></w:p><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"items": [
            {"note": "A1\nA2"},
            {"note": "B1\nB2"}
        ]}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("A1") && xml.contains("A2"));
    assert!(xml.contains("B1") && xml.contains("B2"));
    // Two iterations × two paragraphs each = four total paragraphs.
    assert_eq!(
        xml.matches("<w:p").count(),
        4,
        "each two-line iteration produces two paragraphs"
    );
    assert!(!xml.contains("{%"));
    assert!(
        !xml.contains("w:br"),
        "SplitParagraph must not emit <w:br/>"
    );
}

// ── Policy does not affect non-multiline values ───────────────────────────────

#[test]
fn both_policies_identical_for_single_line_values() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{name}}</w:t></w:r></w:p></w:body></w:document>"#;

    let r_wb = template_word_break(doc_xml)
        .render(json!({"name": "Ada"}))
        .unwrap();
    let r_sp = template_split(doc_xml)
        .render(json!({"name": "Ada"}))
        .unwrap();

    let xml_wb = common::extract_document_xml(&r_wb);
    let xml_sp = common::extract_document_xml(&r_sp);

    // Both produce "Ada", one paragraph, no breaks.
    assert!(xml_wb.contains("Ada") && xml_sp.contains("Ada"));
    assert_eq!(xml_wb.matches("<w:p").count(), 1);
    assert_eq!(xml_sp.matches("<w:p").count(), 1);
    assert!(!xml_wb.contains("w:br") && !xml_sp.contains("w:br"));
}

// ── Policy interacts correctly with MissingValuePolicy ───────────────────────

#[test]
fn insert_word_break_with_missing_value_empty_policy() {
    // MissingValuePolicy::Empty returns ""; no newline → no break.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{missing}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = docx_templating::Template::from_source(make_source(doc_xml))
        .unwrap()
        .with_options(
            TemplateOptions::default()
                .missing_value_policy(MissingValuePolicy::Empty)
                .line_break_policy(LineBreakPolicy::InsertWordBreak),
        )
        .render(json!({}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(
        !xml.contains("w:br"),
        "empty value must not produce a break"
    );
}

#[test]
fn split_paragraph_with_missing_value_empty_policy() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{missing}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = docx_templating::Template::from_source(make_source(doc_xml))
        .unwrap()
        .with_options(
            TemplateOptions::default()
                .missing_value_policy(MissingValuePolicy::Empty)
                .line_break_policy(LineBreakPolicy::SplitParagraph),
        )
        .render(json!({}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    // Empty string → no newline → no split.
    assert_eq!(xml.matches("<w:p").count(), 1, "empty value must not split");
}

// ── Edge cases ────────────────────────────────────────────────────────────────

#[test]
fn insert_word_break_trailing_newline_produces_empty_last_segment() {
    // "line\n" → segments ["line", ""] → one break, second segment empty.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"v": "line\n"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("line"));
    assert_eq!(xml.matches("w:br").count(), 1);
    assert_eq!(xml.matches("<w:p").count(), 1);
}

#[test]
fn split_paragraph_trailing_newline_produces_extra_empty_paragraph() {
    // "line\n" → ["line", ""] → two paragraphs.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"v": "line\n"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("line"));
    assert_eq!(
        xml.matches("<w:p").count(),
        2,
        "trailing newline → two paragraphs"
    );
}

#[test]
fn insert_word_break_leading_newline_produces_empty_first_segment() {
    // "\nline" → ["", "line"] → one break, first segment empty.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"v": "\nline"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("line"));
    assert_eq!(xml.matches("w:br").count(), 1);
}

#[test]
fn split_paragraph_leading_newline_produces_extra_empty_paragraph() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_split(doc_xml)
        .render(json!({"v": "\nline"}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("line"));
    assert_eq!(xml.matches("<w:p").count(), 2);
}

#[test]
fn number_value_with_newline_is_not_possible_but_string_cast_works() {
    // Numbers never contain \n so policy makes no difference — smoke test only.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{count}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"count": 42}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("42"));
    assert!(!xml.contains("w:br"));
}

#[test]
fn boolean_value_with_word_break_policy() {
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{flag}}</w:t></w:r></w:p></w:body></w:document>"#;
    let rendered = template_word_break(doc_xml)
        .render(json!({"flag": true}))
        .unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("true"));
    assert!(!xml.contains("w:br"));
}

// ── Regression: existing tests unaffected by new policies ────────────────────

#[test]
fn variable_replacement_unaffected_by_insert_word_break_default() {
    // Ensure the default (InsertWordBreak) doesn't change single-line rendering.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello {{name}}!</w:t></w:r></w:p></w:body></w:document>"#;
    let template = docx_templating::Template::from_source(make_source(doc_xml)).unwrap();
    let rendered = template.render(json!({"name": "Ada"})).unwrap();
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("Hello Ada!"));
    assert!(!xml.contains("w:br"));
    assert!(!xml.contains("{{"));
}

#[test]
fn xml_escaping_unaffected_by_line_break_policy() {
    // Special characters in a non-newline value must still be escaped
    // regardless of which policy is active.
    let doc_xml = br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{{v}}</w:t></w:r></w:p></w:body></w:document>"#;

    for policy in [
        LineBreakPolicy::InsertWordBreak,
        LineBreakPolicy::SplitParagraph,
    ] {
        let rendered = template_with_opts(
            doc_xml,
            TemplateOptions::default().line_break_policy(policy),
        )
        .render(json!({"v": "Ada & <Co>"}))
        .unwrap();
        let xml = common::extract_document_xml(&rendered);

        assert!(
            xml.contains("Ada &amp; &lt;Co&gt;"),
            "escaping must work for policy {:?}",
            policy
        );
        assert!(
            !xml.contains("Ada & <Co>"),
            "unescaped content must not appear"
        );
    }
}
