//! Number and date filters through the public template API.

mod common;

use docx_templating::package::InMemoryPackageSource;
use docx_templating::{Error, RenderError, Template};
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

fn source(document_xml: &str) -> InMemoryPackageSource {
    let mut source = InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );
    source.add_part("word/document.xml", document_xml.as_bytes().to_vec());
    source
}

fn template(body: &str) -> Template<InMemoryPackageSource> {
    Template::from_source(source(&document(body))).expect("template must load")
}

fn render_text(template: &Template<InMemoryPackageSource>, context: serde_json::Value) -> String {
    let rendered = template.render(context).expect("render must succeed");
    common::extract_document_xml(&rendered)
}

#[test]
fn number_filters_format_placeholders() {
    let template = template(&format!(
        "{}{}{}{}",
        paragraph("{{amount | round: 2}}"),
        paragraph("{{amount | fixed: 2}}"),
        paragraph("{{amount | round: 2 | thousands}}"),
        paragraph("{{rate | percent: 1}}"),
    ));

    let xml = render_text(&template, json!({ "amount": 1234.5678, "rate": 0.1234 }));

    assert!(xml.contains(">1234.57<"), "{xml}");
    assert!(xml.contains(">1,234.57<"), "{xml}");
    assert!(xml.contains(">12.3%<"), "{xml}");
}

#[test]
fn number_filters_accept_a_numeric_string() {
    let template = template(&paragraph("{{amount | thousands}}"));
    let xml = render_text(&template, json!({ "amount": "1234567.5" }));
    assert!(xml.contains(">1,234,567.5<"), "{xml}");
}

#[test]
fn number_filters_work_in_conditions() {
    let body = format!(
        "{}{}{}",
        paragraph("{% if amount | round: 2 > 10 %}"),
        paragraph("large"),
        paragraph("{% endif %}"),
    );
    let xml = render_text(&template(&body), json!({ "amount": 10.005 }));
    assert!(xml.contains(">large<"), "{xml}");
}

#[test]
fn a_non_numeric_value_is_a_filter_error() {
    let error = template(&paragraph("{{amount | round: 2}}"))
        .render(json!({ "amount": "not a number" }))
        .expect_err("round needs a number");

    assert!(
        matches!(
            error,
            Error::Render(RenderError::FilterFailed { ref name, .. }) if name == "round"
        ),
        "{error:?}"
    );
    assert!(error.to_string().contains("not a number"), "{error}");
}

#[cfg(feature = "dates")]
#[test]
fn date_formats_an_iso_value() {
    let template = template(&format!(
        "{}{}",
        paragraph("{{created_at | date: \"%Y-%m-%d\"}}"),
        paragraph("{{created_at | date: \"%d %B %Y at %H:%M\"}}"),
    ));

    let xml = render_text(&template, json!({ "created_at": "2024-06-01T12:34:56Z" }));
    assert!(xml.contains(">2024-06-01<"), "{xml}");
    assert!(xml.contains(">01 June 2024 at 12:34<"), "{xml}");
}

#[cfg(feature = "dates")]
#[test]
fn date_formats_a_naive_value_without_a_zone() {
    let template = template(&paragraph("{{created_at | date: \"%Y-%m-%d %H:%M\"}}"));
    let xml = render_text(&template, json!({ "created_at": "2024-06-01T12:34:56" }));
    assert!(xml.contains(">2024-06-01 12:34<"), "{xml}");
}

#[cfg(feature = "dates")]
#[test]
fn date_reads_epoch_seconds() {
    let template = template(&paragraph("{{created_at | date: \"%Y-%m-%dT%H:%M:%SZ\"}}"));
    let xml = render_text(&template, json!({ "created_at": 1_717_245_296 }));
    assert!(xml.contains(">2024-06-01T12:34:56Z<"), "{xml}");
}

#[cfg(feature = "dates")]
#[test]
fn timezone_then_date_converts_across_zones() {
    let template = template(&format!(
        "{}{}",
        paragraph("{{created_at | timezone: \"Europe/Paris\" | date: \"%H:%M\"}}"),
        paragraph("{{created_at | timezone: \"America/New_York\" | date: \"%H:%M\"}}"),
    ));

    let xml = render_text(&template, json!({ "created_at": "2024-06-01T12:00:00Z" }));
    assert!(xml.contains(">14:00<"), "{xml}");
    assert!(xml.contains(">08:00<"), "{xml}");
}

#[cfg(feature = "dates")]
#[test]
fn timezone_attaches_a_zone_to_a_naive_value() {
    let template = template(&paragraph(
        "{{created_at | timezone: \"Asia/Tokyo\" | date: \"%H:%M\"}}",
    ));
    let xml = render_text(&template, json!({ "created_at": "2024-06-01T12:00:00" }));
    assert!(xml.contains(">12:00<"), "{xml}");
}

#[cfg(feature = "dates")]
#[test]
fn an_unknown_time_zone_is_a_filter_error() {
    let error = template(&paragraph("{{created_at | timezone: \"Mars/Olympus\"}}"))
        .render(json!({ "created_at": "2024-06-01T12:00:00Z" }))
        .expect_err("an unknown zone must fail");

    assert!(
        matches!(
            error,
            Error::Render(RenderError::FilterFailed { ref name, .. }) if name == "timezone"
        ),
        "{error:?}"
    );
    assert!(error.to_string().contains("unknown time zone"), "{error}");
}

#[cfg(feature = "dates")]
#[test]
fn a_format_that_needs_a_zone_fails_for_a_naive_value() {
    let error = template(&paragraph("{{created_at | date: \"%z\"}}"))
        .render(json!({ "created_at": "2024-06-01T12:00:00" }))
        .expect_err("a naive value has no offset to format");

    assert!(
        matches!(
            error,
            Error::Render(RenderError::FilterFailed { ref name, .. }) if name == "date"
        ),
        "{error:?}"
    );
    assert!(error.to_string().contains("cannot format"), "{error}");
}
