//! Thread safety contract.
//!
//! A loaded template is immutable, so a caller can share one behind an `Arc`
//! and render several documents at the same time. These tests pin the bounds
//! and exercise the shape a web handler uses.

mod common;

use docx_templating::{Context, RenderedDocument, Template, TemplateOptions};
use serde_json::json;
use std::sync::Arc;

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn the_public_types_are_send_and_sync() {
    assert_send_sync::<Template>();
    assert_send_sync::<Context>();
    assert_send_sync::<RenderedDocument>();
    assert_send_sync::<TemplateOptions>();
    assert_send_sync::<docx_templating::Error>();
}

#[test]
fn one_template_renders_on_several_threads() {
    let template = Arc::new(
        Template::from_bytes(common::load_fixture("inline/simple.docx"))
            .expect("template must load"),
    );

    let handles: Vec<_> = (0..4)
        .map(|index| {
            let template = Arc::clone(&template);
            std::thread::spawn(move || {
                let name = format!("Person {index}");
                let rendered = template
                    .render(json!({ "name": name }))
                    .expect("render must succeed");
                (name, common::extract_document_xml(&rendered))
            })
        })
        .collect();

    for handle in handles {
        let (name, xml) = handle.join().expect("worker must not panic");
        assert!(
            xml.contains(&format!("Hello {name}!")),
            "worker for {name} produced: {xml}"
        );
    }
}
