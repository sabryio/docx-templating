//! Filter expressions: `{{value | filter}}` and `{{value | filter: "arg"}}`.

mod common;

use docx_templating::package::InMemoryPackageSource;
use docx_templating::{Error, FilterError, RenderError, Template, TemplateOptions};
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

fn template(body: &str) -> Template<InMemoryPackageSource> {
    Template::from_source(source(&[("word/document.xml", &document(body))]))
        .expect("template must load")
}

fn render_text(template: &Template<InMemoryPackageSource>, context: serde_json::Value) -> String {
    let rendered = template.render(context).expect("render must succeed");
    common::extract_document_xml(&rendered)
}

#[test]
fn filters_transform_variable_text() {
    let template = template(&format!(
        "{}{}{}",
        paragraph("{{name | upper}}"),
        paragraph("{{name | lower}}"),
        paragraph("{{name | trim}}"),
    ));

    let xml = render_text(&template, json!({ "name": "  Ada  " }));
    assert!(xml.contains("  ADA  "), "{xml}");
    assert!(xml.contains("  ada  "), "{xml}");
    assert!(xml.contains(">Ada<"), "{xml}");
}

#[test]
fn filters_apply_left_to_right() {
    let template = template(&paragraph("{{name | trim | upper}}"));
    let xml = render_text(&template, json!({ "name": "  ada  " }));
    assert!(xml.contains(">ADA<"), "{xml}");
}

#[test]
fn default_replaces_a_missing_path() {
    let template = template(&paragraph("{{nickname | default: \"friend\"}}"));
    let xml = render_text(&template, json!({}));
    assert!(xml.contains(">friend<"), "{xml}");
}

#[test]
fn default_replaces_a_null_value() {
    let template = template(&paragraph("{{nickname | default: \"friend\"}}"));
    let xml = render_text(&template, json!({ "nickname": null }));
    assert!(xml.contains(">friend<"), "{xml}");
}

#[test]
fn default_keeps_a_present_value() {
    let template = template(&paragraph("{{nickname | default: \"friend\"}}"));
    let xml = render_text(&template, json!({ "nickname": "Ada" }));
    assert!(xml.contains(">Ada<"), "{xml}");
}

#[test]
fn len_counts_a_string_array_and_object() {
    let template = template(&format!(
        "{}{}{}",
        paragraph("{{name | len}}"),
        paragraph("{{items | len}}"),
        paragraph("{{user | len}}"),
    ));

    let xml = render_text(
        &template,
        json!({
            "name": "héllo",
            "items": [1, 2, 3],
            "user": { "name": "Ada", "age": 36 },
        }),
    );
    assert!(xml.contains(">5<"), "{xml}");
    assert!(xml.contains(">3<"), "{xml}");
    assert!(xml.contains(">2<"), "{xml}");
}

#[test]
fn join_uses_the_argument_as_separator() {
    let template = template(&paragraph("{{items | join: \" + \"}}"));
    let xml = render_text(&template, json!({ "items": ["a", "b", "c"] }));
    assert!(xml.contains(">a + b + c<"), "{xml}");
}

#[test]
fn filters_work_in_a_condition() {
    let template = template(&format!(
        "{}{}{}{}{}",
        paragraph("{% if items | len %}"),
        paragraph("many"),
        paragraph("{% else %}"),
        paragraph("none"),
        paragraph("{% endif %}"),
    ));

    let xml = render_text(&template, json!({ "items": [1, 2] }));
    assert!(xml.contains(">many<"), "{xml}");
    assert!(!xml.contains(">none<"), "{xml}");
}

#[test]
fn a_filtered_condition_can_be_false() {
    let template = template(&format!(
        "{}{}{}{}{}",
        paragraph("{% if items | len %}"),
        paragraph("many"),
        paragraph("{% else %}"),
        paragraph("none"),
        paragraph("{% endif %}"),
    ));

    let xml = render_text(&template, json!({ "items": [] }));
    assert!(xml.contains(">none<"), "{xml}");
    assert!(!xml.contains(">many<"), "{xml}");
}

#[test]
fn filters_work_inside_a_loop_body() {
    let template = template(&format!(
        "{}{}{}",
        paragraph("{% for item in items %}"),
        paragraph("{{item | upper}}"),
        paragraph("{% endfor %}"),
    ));

    let xml = render_text(&template, json!({ "items": ["a", "b"] }));
    assert!(xml.contains(">A<"), "{xml}");
    assert!(xml.contains(">B<"), "{xml}");
}

#[test]
fn a_custom_filter_can_change_an_iterable() {
    let options = TemplateOptions::default().filter("reverse", |value, _| {
        let items = value
            .as_array()
            .ok_or_else(|| FilterError::new("value is not an array"))?;
        Ok(serde_json::Value::Array(
            items.iter().rev().cloned().collect(),
        ))
    });
    let template = template(&format!(
        "{}{}{}",
        paragraph("{% for item in items | reverse %}"),
        paragraph("{{item}}"),
        paragraph("{% endfor %}"),
    ))
    .with_options(options);

    let xml = render_text(&template, json!({ "items": ["a", "b", "c"] }));
    let first = xml.find(">c<").expect("c must render");
    let last = xml.find(">a<").expect("a must render");
    assert!(first < last, "{xml}");
}

#[test]
fn a_custom_filter_is_available_to_the_template() {
    let options = TemplateOptions::default().filter("shout", |value, _| {
        let text = value
            .as_str()
            .ok_or_else(|| FilterError::new("value is not a string"))?;
        Ok(serde_json::Value::String(format!(
            "{}!",
            text.to_uppercase()
        )))
    });
    let template = template(&paragraph("{{name | shout}}")).with_options(options);

    let xml = render_text(&template, json!({ "name": "Ada" }));
    assert!(xml.contains(">ADA!<"), "{xml}");
}

#[test]
fn an_unknown_filter_is_a_clear_error() {
    let template = template(&paragraph("{{name | nope}}"));
    let error = template
        .render(json!({ "name": "Ada" }))
        .expect_err("unknown filter must fail");

    assert!(
        matches!(
            error,
            Error::Render(RenderError::UnknownFilter { ref name, .. }) if name == "nope"
        ),
        "{error:?}"
    );
    assert!(error.to_string().contains("unknown filter 'nope'"));
}

#[test]
fn a_filter_failure_is_a_clear_error() {
    let template = template(&paragraph("{{items | upper}}"));
    let error = template
        .render(json!({ "items": [1, 2] }))
        .expect_err("upper must reject an array");

    assert!(
        matches!(
            error,
            Error::Render(RenderError::FilterFailed { ref name, .. }) if name == "upper"
        ),
        "{error:?}"
    );
    assert!(error.to_string().contains("filter 'upper' failed"));
}

#[test]
fn a_bare_missing_value_still_uses_the_policy() {
    let options = TemplateOptions::default()
        .missing_value_policy(docx_templating::MissingValuePolicy::KeepPlaceholder);
    let template = template(&paragraph(
        "{{nickname}} {{nickname | default: \"friend\"}}",
    ))
    .with_options(options);

    let xml = render_text(&template, json!({}));
    assert!(xml.contains("{{nickname}} friend"), "{xml}");
}

#[test]
fn filters_work_in_a_header() {
    let header = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:hdr xmlns:w="{WORD}">{}</w:hdr>"#,
        paragraph("{{name | upper}}")
    );
    let template = Template::from_source(source(&[
        ("word/document.xml", &document(&paragraph("Body"))),
        ("word/header1.xml", &header),
    ]))
    .expect("template must load")
    .with_options(TemplateOptions::default().headers_and_footers(true));

    let rendered = template
        .render(json!({ "name": "Ada" }))
        .expect("render must succeed");
    let xml = common::extract_part_xml(&rendered, "word/header1.xml");
    assert!(xml.contains(">ADA<"), "{xml}");
}
