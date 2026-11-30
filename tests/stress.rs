//! Stress tests for deep nesting and large documents.
//!
//! These prove the pipeline renders or fails cleanly at the limits named in the
//! spec: 50 nested loops and 5,000 blocks. They run with the normal suite; each
//! case finishes in well under a second on a developer machine, so none of them
//! is marked `#[ignore]`.

mod common;

use std::time::Instant;

use serde_json::json;

const NESTING_DEPTH: usize = 50;
const BLOCK_COUNT: usize = 5_000;

/// Wrap a body fragment in a minimal `word/document.xml`.
fn document(body: &str) -> Vec<u8> {
    format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
    )
    .into_bytes()
}

/// Build a document with `depth` nested block loops around one placeholder.
///
/// Each loop tag sits alone in its own paragraph, which is the supported block
/// placement. The innermost paragraph prints the value bound by the deepest
/// loop.
fn nested_loops_document(depth: usize) -> Vec<u8> {
    let mut body = String::new();
    for level in 0..depth {
        let iterable = if level == 0 {
            "items".to_owned()
        } else {
            format!("item{}", level - 1)
        };
        body.push_str(&format!(
            "<w:p><w:r><w:t>{{% for item{level} in {iterable} %}}</w:t></w:r></w:p>"
        ));
    }
    body.push_str(&format!(
        "<w:p><w:r><w:t>{{{{item{}}}}}</w:t></w:r></w:p>",
        depth - 1
    ));
    for _ in 0..depth {
        body.push_str("<w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>");
    }
    document(&body)
}

/// Build a context that gives every loop exactly one element.
///
/// `items` is an array whose single element is itself an array, and so on. The
/// leaf is the string `deep`.
fn nested_loops_context(depth: usize) -> serde_json::Value {
    let mut value = json!(["deep"]);
    for _ in 0..depth - 1 {
        value = json!([value]);
    }
    json!({ "items": value })
}

/// Build a document with `count` paragraphs. When `templated` is true every
/// paragraph carries a `{{value}}` placeholder.
fn large_document(count: usize, templated: bool) -> Vec<u8> {
    let mut body = String::with_capacity(count * 64);
    for index in 0..count {
        if templated {
            body.push_str(&format!(
                "<w:p><w:r><w:t>Row {index}: {{{{value}}}}</w:t></w:r></w:p>"
            ));
        } else {
            body.push_str(&format!("<w:p><w:r><w:t>Row {index}</w:t></w:r></w:p>"));
        }
    }
    document(&body)
}

#[test]
fn fifty_nested_loops_render_without_overflow() {
    let xml = nested_loops_document(NESTING_DEPTH);
    let template =
        common::template_from_document_xml(&xml).expect("nested loop template must load");
    let rendered = template
        .render(nested_loops_context(NESTING_DEPTH))
        .expect("nested loops must render");
    let output = common::extract_document_xml(&rendered);

    assert_eq!(
        output.matches("deep").count(),
        1,
        "the innermost value must be rendered exactly once"
    );
    assert!(!output.contains("{%"), "no loop tags may remain");
    assert!(!output.contains("{{"), "no placeholders may remain");
}

#[test]
fn five_thousand_templated_blocks_render_quickly() {
    let xml = large_document(BLOCK_COUNT, true);
    let template = common::template_from_document_xml(&xml).expect("large template must load");

    let started = Instant::now();
    let rendered = template
        .render(json!({ "value": "hello" }))
        .expect("large document must render");
    let elapsed = started.elapsed();
    let output = common::extract_document_xml(&rendered);

    assert_eq!(
        output.matches("<w:p>").count(),
        BLOCK_COUNT,
        "every paragraph must survive"
    );
    assert!(
        output.contains("Row 0: hello"),
        "the first paragraph must be rendered"
    );
    assert!(
        output.contains(&format!("Row {}: hello", BLOCK_COUNT - 1)),
        "the last paragraph must be rendered"
    );
    assert!(!output.contains("{{"), "no placeholders may remain");
    assert!(
        elapsed.as_secs() < 10,
        "5,000 blocks took {elapsed:?}. Rendering is linear in the number of edits, so \
         this takes well under a second; a quadratic overlap check used to push it past \
         ten seconds"
    );
}

#[test]
fn five_thousand_blocks_round_trip_byte_identically() {
    let xml = large_document(BLOCK_COUNT, false);
    let template = common::template_from_document_xml(&xml).expect("large template must load");
    let rendered = template
        .render(json!({}))
        .expect("untouched large document must render");
    let output = common::extract_document_xml(&rendered);

    assert_eq!(
        output,
        String::from_utf8(xml).expect("document is UTF-8"),
        "a 5,000 block document without template syntax must round trip byte identically"
    );
}
