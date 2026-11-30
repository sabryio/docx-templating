//! Public API ergonomics.
//!
//! These tests pin the shapes a caller relies on: one `render` call that takes
//! JSON, a context or a borrowed struct; a `Template` named without its source
//! parameter; bytes accepted as a slice or a `Vec`; and a rendered document
//! that works anywhere bytes are expected.

mod common;

use docx_templating::{Context, Error, IntoContext, Template};
use serde::Serialize;
use serde_json::json;

/// A template type named without its source parameter.
///
/// The parameter defaults to `ZipPackageSource`, so plain `Template` is the
/// type a caller writes in their own signatures.
fn render(template: &Template, data: impl IntoContext) -> String {
    let rendered = template.render(data).expect("render must succeed");
    common::extract_document_xml(&rendered)
}

fn simple_template() -> Template {
    let bytes = common::load_fixture("inline/simple.docx");
    // A byte slice converts into the owned buffer the loader wants.
    Template::from_bytes(&bytes[..]).expect("template must load")
}

#[derive(Serialize)]
struct Data {
    name: &'static str,
}

#[test]
fn render_accepts_json_a_context_and_a_borrowed_struct() {
    let template = simple_template();
    let context = Context::from_json(json!({ "name": "Ada" }));

    let outputs = [
        render(&template, json!({ "name": "Ada" })),
        render(&template, Context::from_json(json!({ "name": "Ada" }))),
        render(&template, &context),
        render(&template, &Data { name: "Ada" }),
    ];

    for xml in outputs {
        assert!(xml.contains("Hello Ada!"), "unexpected output: {xml}");
    }
}

#[test]
fn a_default_context_is_an_empty_object() {
    let template = simple_template();

    let error = template
        .render(Context::default())
        .expect_err("a template that needs a name must fail on an empty context");

    assert!(error.is_missing_value(), "unexpected error: {error}");
}

#[test]
fn from_bytes_accepts_a_slice_or_a_vec() {
    let bytes = common::load_fixture("inline/simple.docx");

    let from_slice = Template::from_bytes(&bytes[..]).expect("slice must load");
    let from_vec = Template::from_bytes(bytes).expect("vec must load");

    for template in [from_slice, from_vec] {
        let xml = render(&template, json!({ "name": "Ada" }));
        assert!(xml.contains("Hello Ada!"), "unexpected output: {xml}");
    }
}

#[test]
fn rendered_document_is_usable_wherever_bytes_are() {
    fn length_of(data: impl AsRef<[u8]>) -> usize {
        data.as_ref().len()
    }

    let template = simple_template();
    let rendered = template.render(json!({ "name": "Ada" })).expect("render");

    assert_eq!(length_of(&rendered), rendered.as_bytes().len());
    assert!(rendered.as_ref().starts_with(b"PK"));

    let bytes: Vec<u8> = rendered.into();
    assert!(bytes.starts_with(b"PK"));
}

#[test]
fn render_to_writer_writes_the_same_package() {
    let template = simple_template();
    let expected = template
        .render(json!({ "name": "Ada" }))
        .expect("render must succeed");

    let mut output = std::io::Cursor::new(Vec::new());
    template
        .render_to_writer(json!({ "name": "Ada" }), &mut output)
        .expect("render must succeed");

    let bytes = output.into_inner();
    assert!(bytes.starts_with(b"PK"), "output is not a ZIP archive");
    assert_eq!(bytes, expected.as_bytes());
}

#[test]
fn the_free_render_function_loads_and_renders_in_one_call() {
    let rendered = docx_templating::render(
        "tests/fixtures/inline/simple.docx",
        json!({ "name": "Ada" }),
    )
    .expect("render must succeed");

    assert!(common::extract_document_xml(&rendered).contains("Hello Ada!"));
}

#[test]
fn a_missing_value_error_is_recognizable() {
    let template = simple_template();

    let error = template.render(json!({})).expect_err("render must fail");

    assert!(error.is_missing_value(), "unexpected error: {error}");
    assert!(
        !matches!(error, Error::Placement(_)),
        "a missing value is not a placement error"
    );
}
