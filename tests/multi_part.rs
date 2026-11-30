//! Headers, footers, footnotes and endnotes.

mod common;

use docx_templating::package::InMemoryPackageSource;
use docx_templating::{Template, TemplateOptions};
use serde_json::json;

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn paragraph(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

fn document(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{WORD}"><w:body>{body}</w:body></w:document>"#
    )
}

fn part(root: &str, body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:{root} xmlns:w="{WORD}">{body}</w:{root}>"#
    )
}

fn source(parts: &[(&str, &str)]) -> InMemoryPackageSource {
    let mut source = InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );
    for (name, xml) in parts {
        source.add_part(*name, xml.as_bytes().to_vec());
    }
    source
}

fn template(parts: &[(&str, &str)]) -> Template<InMemoryPackageSource> {
    Template::from_source(source(parts)).expect("template must load")
}

fn parts() -> Vec<(&'static str, String)> {
    vec![
        ("word/document.xml", document(&paragraph("Body {{name}}"))),
        (
            "word/header1.xml",
            part("hdr", &paragraph("Header {{name}}")),
        ),
        (
            "word/footer1.xml",
            part("ftr", &paragraph("Footer {{name}}")),
        ),
        (
            "word/footnotes.xml",
            part(
                "footnotes",
                &format!(
                    r#"<w:footnote w:id="1">{}</w:footnote>"#,
                    paragraph("Note {{name}}")
                ),
            ),
        ),
        (
            "word/endnotes.xml",
            part(
                "endnotes",
                &format!(
                    r#"<w:endnote w:id="1">{}</w:endnote>"#,
                    paragraph("End {{name}}")
                ),
            ),
        ),
    ]
}

fn as_slices<'a>(parts: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    parts
        .iter()
        .map(|(name, xml)| (*name, xml.as_str()))
        .collect()
}

#[test]
fn secondary_parts_are_copied_until_they_are_enabled() {
    let parts = parts();
    let template = template(&as_slices(&parts));
    let rendered = template
        .render(json!({ "name": "Ada" }))
        .expect("render must succeed");

    assert!(
        common::extract_part_xml(&rendered, "word/document.xml").contains("Body Ada"),
        "the main document must always render"
    );
    assert!(
        common::extract_part_xml(&rendered, "word/header1.xml").contains("Header {{name}}"),
        "a header is not templated by default"
    );
    assert!(
        common::extract_part_xml(&rendered, "word/footnotes.xml").contains("Note {{name}}"),
        "footnotes are not templated by default"
    );
}

#[test]
fn headers_and_footers_are_rendered_when_enabled() {
    let parts = parts();
    let template = template(&as_slices(&parts))
        .with_options(TemplateOptions::default().headers_and_footers(true));
    let rendered = template
        .render(json!({ "name": "Ada" }))
        .expect("render must succeed");

    assert!(common::extract_part_xml(&rendered, "word/header1.xml").contains("Header Ada"));
    assert!(common::extract_part_xml(&rendered, "word/footer1.xml").contains("Footer Ada"));
    assert!(
        common::extract_part_xml(&rendered, "word/footnotes.xml").contains("Note {{name}}"),
        "footnotes stay off when only headers are enabled"
    );
}

#[test]
fn footnotes_and_endnotes_are_rendered_when_enabled() {
    let parts = parts();
    let template =
        template(&as_slices(&parts)).with_options(TemplateOptions::default().footnotes(true));
    let rendered = template
        .render(json!({ "name": "Ada" }))
        .expect("render must succeed");

    assert!(common::extract_part_xml(&rendered, "word/footnotes.xml").contains("Note Ada"));
    assert!(common::extract_part_xml(&rendered, "word/endnotes.xml").contains("End Ada"));
    assert!(
        common::extract_part_xml(&rendered, "word/header1.xml").contains("Header {{name}}"),
        "headers stay off when only notes are enabled"
    );
}

#[test]
fn a_loop_works_inside_a_header() {
    let header = part(
        "hdr",
        &format!(
            "{}{}{}",
            paragraph("{% for item in items %}"),
            paragraph("{{item}}"),
            paragraph("{% endfor %}")
        ),
    );
    let mut parts = parts();
    parts[1] = ("word/header1.xml", header);

    let template = template(&as_slices(&parts))
        .with_options(TemplateOptions::default().headers_and_footers(true));
    let rendered = template
        .render(json!({ "name": "Ada", "items": ["one", "two"] }))
        .expect("render must succeed");

    let header = common::extract_part_xml(&rendered, "word/header1.xml");
    assert!(header.contains("one"), "{header}");
    assert!(header.contains("two"), "{header}");
    assert!(!header.contains("{% for"), "{header}");
}

#[test]
fn a_missing_value_in_a_header_is_reported_with_its_part() {
    let mut parts = parts();
    parts[1] = (
        "word/header1.xml",
        part("hdr", &paragraph("Header {{title}}")),
    );
    let template = template(&as_slices(&parts))
        .with_options(TemplateOptions::default().headers_and_footers(true));

    let error = template
        .render(json!({ "name": "Ada" }))
        .expect_err("the header needs a title");

    assert!(error.is_missing_value());
    assert!(error.to_string().contains("word/header1.xml"), "{error}");
    assert!(error.to_string().contains("title"), "{error}");
}

#[test]
fn a_disabled_part_may_hold_anything() {
    let mut parts = parts();
    // A paragraph that would not bind, kept in a part the render ignores.
    parts[1] = (
        "word/header1.xml",
        part("hdr", &paragraph("{% for item in items %}")),
    );

    let template = template(&as_slices(&parts));
    let rendered = template
        .render(json!({ "name": "Ada" }))
        .expect("a disabled part is not parsed");

    assert!(
        common::extract_part_xml(&rendered, "word/header1.xml").contains("{% for item in items %}")
    );
}

#[test]
fn a_broken_enabled_part_fails_the_render() {
    let mut parts = parts();
    parts[1] = (
        "word/header1.xml",
        part("hdr", &paragraph("{% for item in items %}")),
    );

    let template = template(&as_slices(&parts))
        .with_options(TemplateOptions::default().headers_and_footers(true));
    let error = template
        .render(json!({ "name": "Ada" }))
        .expect_err("the loop has no end");

    assert!(matches!(
        error,
        docx_templating::Error::Placement(docx_templating::BindingError::UnclosedBlock { .. })
    ));
}

#[test]
fn a_diagnostic_finds_the_paragraph_in_a_header() {
    let mut parts = parts();
    parts[1] = (
        "word/header1.xml",
        part(
            "hdr",
            &format!("{}{}", paragraph("Page"), paragraph("{% endif %}")),
        ),
    );

    let template = template(&as_slices(&parts))
        .with_options(TemplateOptions::default().headers_and_footers(true));
    let error = template
        .render(json!({ "name": "Ada" }))
        .expect_err("the tag has no opening block");

    let diagnostic = template.diagnostic(&error);
    assert_eq!(diagnostic.part(), Some("word/header1.xml"));
    assert_eq!(diagnostic.line(), Some(2));
    assert_eq!(diagnostic.column(), Some(1));
    assert!(diagnostic.to_string().contains("2 | {% endif %}"));
}

#[test]
fn a_package_with_relationships_renders_every_part() {
    let template = Template::from_bytes(common::load_fixture("multi-part/mixed.docx"))
        .expect("the fixture must load")
        .with_options(
            TemplateOptions::default()
                .headers_and_footers(true)
                .footnotes(true),
        );

    let rendered = template
        .render(json!({ "name": "Ada", "items": ["one", "two"] }))
        .expect("render must succeed");

    let body = common::extract_part_xml(&rendered, "word/document.xml");
    assert!(body.contains("Body Ada"), "{body}");
    assert!(body.contains("<w:b/>"), "body formatting is kept: {body}");

    let header = common::extract_part_xml(&rendered, "word/header1.xml");
    assert!(header.contains("one"), "{header}");
    assert!(header.contains("two"), "{header}");
    assert!(!header.contains("{% for"), "{header}");

    assert!(
        common::extract_part_xml(&rendered, "word/footer1.xml").contains("Footer Ada"),
        "the footer must render"
    );
    assert!(
        common::extract_part_xml(&rendered, "word/footnotes.xml").contains("Note Ada"),
        "the footnotes must render"
    );
    assert!(
        common::extract_part_xml(&rendered, "word/_rels/document.xml.rels").contains("header1.xml"),
        "the relationships are copied through"
    );
}

#[test]
fn a_package_with_relationships_keeps_parts_that_are_off() {
    let template = Template::from_bytes(common::load_fixture("multi-part/mixed.docx"))
        .expect("the fixture must load");

    let rendered = template
        .render(json!({ "name": "Ada" }))
        .expect("render must succeed");

    assert!(
        common::extract_part_xml(&rendered, "word/header1.xml").contains("{% for item in items %}"),
        "the header is copied as written"
    );
    assert!(
        common::extract_part_xml(&rendered, "word/footnotes.xml").contains("Note {{name}}"),
        "the footnotes are copied as written"
    );
}
