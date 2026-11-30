//! Comparisons and boolean logic in conditional expressions.

mod common;

use docx_templating::package::InMemoryPackageSource;
use docx_templating::{BindingError, Error, RenderError, Template};
use serde_json::{Value, json};

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn paragraph(text: &str) -> String {
    let text = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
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

fn render(body: &str, context: Value) -> docx_templating::RenderedDocument {
    Template::from_source(source(&document(body)))
        .expect("template must load")
        .render(context)
        .expect("render must succeed")
}

fn condition_result(condition: &str, context: Value) -> String {
    let body = format!(
        "{}{}{}{}{}",
        paragraph(&format!("{{% if {condition} %}}")),
        paragraph("yes"),
        paragraph("{% else %}"),
        paragraph("no"),
        paragraph("{% endif %}"),
    );
    common::extract_document_xml(&render(&body, context))
}

fn assert_true(condition: &str, context: Value) {
    let xml = condition_result(condition, context);
    assert!(xml.contains(">yes<"), "{condition}\n{xml}");
    assert!(!xml.contains(">no<"), "{condition}\n{xml}");
}

fn assert_false(condition: &str, context: Value) {
    let xml = condition_result(condition, context);
    assert!(xml.contains(">no<"), "{condition}\n{xml}");
    assert!(!xml.contains(">yes<"), "{condition}\n{xml}");
}

#[test]
fn equality_matches_strings() {
    assert_true(r#"status == "open""#, json!({ "status": "open" }));
    assert_false(r#"status == "open""#, json!({ "status": "closed" }));
}

#[test]
fn inequality_matches_strings() {
    assert_true(r#"status != "closed""#, json!({ "status": "open" }));
    assert_false(r#"status != "closed""#, json!({ "status": "closed" }));
}

#[test]
fn all_order_comparisons_work_on_numbers() {
    assert_true("total > 10", json!({ "total": 11 }));
    assert_false("total > 10", json!({ "total": 10 }));
    assert_true("total >= 10", json!({ "total": 10 }));
    assert_true("total < 10", json!({ "total": 9 }));
    assert_true("total <= 10", json!({ "total": 10 }));
}

#[test]
fn an_integer_and_a_float_are_equal() {
    assert_true("total == 10.0", json!({ "total": 10 }));
    assert_true("total == 10", json!({ "total": 10.0 }));
}

#[test]
fn boolean_and_null_literals_work() {
    assert_true("active == true", json!({ "active": true }));
    assert_false("active == true", json!({ "active": false }));
    assert_true("missing == null", json!({}));
    assert_true("note == null", json!({ "note": null }));
}

#[test]
fn strings_can_be_ordered() {
    assert_true(r#"name < "banana""#, json!({ "name": "apple" }));
    assert_false(r#"name > "banana""#, json!({ "name": "apple" }));
}

#[test]
fn and_requires_both_sides() {
    assert_true(
        "active and verified",
        json!({ "active": true, "verified": true }),
    );
    assert_false(
        "active and verified",
        json!({ "active": true, "verified": false }),
    );
}

#[test]
fn or_accepts_either_side() {
    assert_true(
        "active or verified",
        json!({ "active": false, "verified": true }),
    );
    assert_false(
        "active or verified",
        json!({ "active": false, "verified": false }),
    );
}

#[test]
fn parentheses_override_precedence() {
    assert_true(
        "(active or verified) and ready",
        json!({ "active": false, "verified": true, "ready": true }),
    );
    assert_false(
        "(active or verified) and ready",
        json!({ "active": false, "verified": true, "ready": false }),
    );
}

#[test]
fn not_binds_around_a_comparison() {
    assert_true("not total > 10", json!({ "total": 5 }));
    assert_false("not total > 10", json!({ "total": 15 }));
}

#[test]
fn a_filtered_value_can_be_compared() {
    assert_true("items | len > 0", json!({ "items": [1] }));
    assert_false("items | len > 0", json!({ "items": [] }));
}

#[test]
fn and_short_circuits_a_bad_comparison() {
    assert_false("false and name > 1", json!({ "name": "Ada" }));
}

#[test]
fn or_short_circuits_a_bad_comparison() {
    assert_true("true or name > 1", json!({ "name": "Ada" }));
}

#[test]
fn a_comparison_works_inside_a_loop() {
    let body = format!(
        "{}{}{}",
        paragraph("{% for item in items %}"),
        paragraph("{% if item.qty > 1 %}{{item.name}}{% endif %}"),
        paragraph("{% endfor %}"),
    );
    let xml = common::extract_document_xml(&render(
        &body,
        json!({
            "items": [
                { "name": "one", "qty": 1 },
                { "name": "two", "qty": 2 }
            ]
        }),
    ));

    assert!(!xml.contains(">one<"), "{xml}");
    assert!(xml.contains(">two<"), "{xml}");
}

#[test]
fn literal_conditions_use_truthiness() {
    assert_true("true", json!({}));
    assert_false("false", json!({}));
    assert_true("1", json!({}));
    assert_false("0", json!({}));
}

#[test]
fn a_comparison_cannot_be_iterated() {
    let body = format!(
        "{}{}{}",
        paragraph("{% for item in total > 10 %}"),
        paragraph("{{item}}"),
        paragraph("{% endfor %}"),
    );
    let error = Template::from_source(source(&document(&body)))
        .expect("template must load")
        .render(json!({ "total": 20 }))
        .expect_err("a comparison is not iterable");

    assert!(
        matches!(
            error,
            Error::Render(RenderError::ExpressionNotSupported { .. })
        ),
        "{error:?}"
    );
}

#[test]
fn an_ordering_mismatch_is_a_clear_error() {
    let error = Template::from_source(source(&document(&format!(
        "{}{}{}",
        paragraph("{% if name > 1 %}"),
        paragraph("yes"),
        paragraph("{% endif %}"),
    ))))
    .expect("template must load")
    .render(json!({ "name": "Ada" }))
    .expect_err("ordering a string and a number must fail");

    assert!(
        matches!(
            error,
            Error::Render(RenderError::InvalidComparison {
                ref left,
                ref right,
                ..
            }) if left == "string" && right == "number"
        ),
        "{error:?}"
    );
}

#[test]
fn a_comparison_cannot_be_inserted_as_text() {
    let error = Template::from_source(source(&document(&paragraph("{{total > 10}}"))))
        .expect("template must load")
        .render(json!({ "total": 20 }))
        .expect_err("a comparison is not a value placeholder");

    assert!(
        matches!(
            error,
            Error::Render(RenderError::ExpressionNotSupported { .. })
        ),
        "{error:?}"
    );
}

fn chain(expression: &str) -> String {
    paragraph(expression)
}

fn inline_chain(context: Value) -> String {
    let body = chain(
        r#"{% if status == "open" %}open{% elif status == "pending" %}pending{% elif status == "closed" %}closed{% else %}unknown{% endif %}"#,
    );
    common::extract_document_xml(&render(&body, context))
}

fn table(rows: &[&str]) -> String {
    let mut out = String::from("<w:tbl>");
    for row in rows {
        out.push_str("<w:tr><w:tc>");
        out.push_str(&paragraph(row));
        out.push_str("</w:tc></w:tr>");
    }
    out.push_str("</w:tbl>");
    out
}

#[test]
fn elif_picks_the_first_true_branch() {
    for (status, expected) in [
        ("open", "open"),
        ("pending", "pending"),
        ("closed", "closed"),
        ("void", "unknown"),
    ] {
        let xml = inline_chain(json!({ "status": status }));
        assert!(xml.contains(&format!(">{expected}<")), "{status}\n{xml}");
        for other in ["open", "pending", "closed", "unknown"] {
            if other != expected {
                assert!(
                    !xml.contains(&format!(">{other}<")),
                    "{status} leaked {other}\n{xml}"
                );
            }
        }
        assert!(!xml.contains("{%"), "{status}\n{xml}");
    }
}

#[test]
fn elif_without_else_removes_everything_when_all_conditions_are_false() {
    let body =
        chain(r#"{% if status == "open" %}open{% elif status == "pending" %}pending{% endif %}"#);
    let xml = common::extract_document_xml(&render(&body, json!({ "status": "closed" })));
    assert!(!xml.contains(">open<"), "{xml}");
    assert!(!xml.contains(">pending<"), "{xml}");
    assert!(!xml.contains("{%"), "{xml}");
}

#[test]
fn elif_conditions_are_evaluated_lazily() {
    // The later branches name a string in an ordering comparison, which is an
    // error on its own. It must not run once an earlier branch wins.
    let body = chain(r#"{% if status == "open" %}open{% elif name > 1 %}bad{% endif %}"#);
    let xml =
        common::extract_document_xml(&render(&body, json!({ "status": "open", "name": "Ada" })));
    assert!(xml.contains(">open<"), "{xml}");
    assert!(!xml.contains(">bad<"), "{xml}");

    let body = chain(
        r#"{% if status == "open" %}open{% elif status == "pending" %}pending{% elif name > 1 %}bad{% endif %}"#,
    );
    let xml = common::extract_document_xml(&render(
        &body,
        json!({ "status": "pending", "name": "Ada" }),
    ));
    assert!(xml.contains(">pending<"), "{xml}");
    assert!(!xml.contains(">bad<"), "{xml}");
}

#[test]
fn elif_works_across_paragraphs_and_removes_unused_tag_paragraphs() {
    let body = format!(
        "{}{}{}{}{}{}{}{}{}",
        paragraph(r#"{% if status == "open" %}"#),
        paragraph("open"),
        paragraph(r#"{% elif status == "pending" %}"#),
        paragraph("pending"),
        paragraph(r#"{% elif status == "closed" %}"#),
        paragraph("closed"),
        paragraph("{% else %}"),
        paragraph("unknown"),
        paragraph("{% endif %}"),
    );

    for (status, expected) in [
        ("open", "open"),
        ("pending", "pending"),
        ("closed", "closed"),
        ("void", "unknown"),
    ] {
        let xml = common::extract_document_xml(&render(&body, json!({ "status": status })));
        assert!(xml.contains(&format!(">{expected}<")), "{status}\n{xml}");
        assert_eq!(xml.matches("<w:p").count(), 1, "{status}\n{xml}");
        assert!(!xml.contains("{%"), "{status}\n{xml}");
    }
}

#[test]
fn elif_works_across_table_rows() {
    let body = table(&[
        r#"{% if status == "open" %}"#,
        "open row",
        r#"{% elif status == "pending" %}"#,
        "pending row",
        "{% else %}",
        "other row",
        "{% endif %}",
    ]);

    for (status, expected) in [
        ("open", "open row"),
        ("pending", "pending row"),
        ("void", "other row"),
    ] {
        let xml = common::extract_document_xml(&render(&body, json!({ "status": status })));
        assert!(xml.contains(&format!(">{expected}<")), "{status}\n{xml}");
        assert_eq!(xml.matches("<w:tr").count(), 1, "{status}\n{xml}");
        assert!(!xml.contains("{%"), "{status}\n{xml}");
        assert!(xml.contains("<w:tbl"), "table must survive\n{xml}");
    }
}

#[test]
fn an_elif_branch_can_hold_nested_blocks() {
    let body = format!(
        "{}{}{}{}{}{}{}{}{}",
        paragraph(r#"{% if status == "open" %}"#),
        paragraph("open"),
        paragraph(r#"{% elif status == "pending" %}"#),
        paragraph("pending"),
        paragraph("{% for item in items %}"),
        paragraph("{{item}}"),
        paragraph("{% endfor %}"),
        paragraph("{% endif %}"),
        paragraph("done"),
    );

    let xml = common::extract_document_xml(&render(
        &body,
        json!({ "status": "pending", "items": ["one", "two"] }),
    ));
    assert!(!xml.contains(">open<"), "{xml}");
    assert!(xml.contains(">one<"), "{xml}");
    assert!(xml.contains(">two<"), "{xml}");
    assert!(!xml.contains("{%"), "{xml}");
}

#[test]
fn elif_conditions_can_use_arithmetic() {
    let body = paragraph(
        "{% if total > 100 %}big{% elif total + tax > 100 %}with tax{% else %}small{% endif %}",
    );
    let xml = common::extract_document_xml(&render(&body, json!({ "total": 90, "tax": 20 })));
    assert!(xml.contains(">with tax<"), "{xml}");
    assert!(!xml.contains(">big<"), "{xml}");
    assert!(!xml.contains(">small<"), "{xml}");
}

#[test]
fn an_elif_without_an_open_if_is_rejected() {
    let body = format!(
        "{}{}{}",
        paragraph("{% elif active %}"),
        paragraph("gone"),
        paragraph("{% endif %}"),
    );
    let error = Template::from_source(source(&document(&body)))
        .expect_err("an orphan elif must fail to load");

    assert!(
        matches!(error, Error::Placement(BindingError::UnexpectedTag { .. })),
        "{error:?}"
    );
}

#[test]
fn an_elif_after_else_is_rejected() {
    let body = format!(
        "{}{}{}{}{}{}{}",
        paragraph("{% if a %}"),
        paragraph("A"),
        paragraph("{% else %}"),
        paragraph("B"),
        paragraph("{% elif c %}"),
        paragraph("C"),
        paragraph("{% endif %}"),
    );
    let error = Template::from_source(source(&document(&body)))
        .expect_err("an elif after else must fail to load");

    assert!(
        matches!(
            error,
            Error::Placement(BindingError::MultipleTagsInBlock { .. })
        ),
        "{error:?}"
    );
}
