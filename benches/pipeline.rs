//! Benchmarks for the load, render and package pipeline.
//!
//! Run them with `cargo bench`. The numbers in the README come from this file.
//!
//! Each group measures one stage, so a regression points at the stage that
//! caused it:
//!
//! - `load` parses a package and binds the template syntax to the tree.
//! - `render` evaluates a loaded template and writes the result package.
//! - `loop` renders the same number of blocks through a paragraph loop and a
//!   table row loop, which are the two placement paths the plan tree supports.

use std::hint::black_box;
use std::io::{Cursor, Read};
use std::time::Duration;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use docx_templating::package::InMemoryPackageSource;
use docx_templating::{RenderedDocument, Template};
use serde_json::{Value, json};

/// Size of the flat document used by the load and render groups.
const PLACEHOLDER_COUNT: usize = 10_000;
/// Number of iterations in the loop group.
const LOOP_ITEMS: usize = 1_000;

/// Wrap a body fragment in a minimal `word/document.xml`.
fn document(body: &str) -> Vec<u8> {
    format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
    )
    .into_bytes()
}

/// One paragraph holding `text`.
fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// A package containing only the parts a render touches.
fn package(document_xml: Vec<u8>) -> InMemoryPackageSource {
    let mut source = InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );
    source.add_part("word/document.xml", document_xml);
    source
}

/// Load a template from a document part.
fn load(document_xml: &[u8]) -> Template<InMemoryPackageSource> {
    let source = package(document_xml.to_vec());
    Template::from_source(source).expect("benchmark template must load")
}

/// A document with `count` paragraphs, each holding a `{{value}}` placeholder.
fn placeholders(count: usize) -> Vec<u8> {
    let mut body = String::with_capacity(count * 64);
    for index in 0..count {
        body.push_str(&paragraph(&format!("Row {index}: {{{{value}}}}")));
    }
    document(&body)
}

/// A document with `count` paragraphs and no template syntax.
fn plain(count: usize) -> Vec<u8> {
    let mut body = String::with_capacity(count * 64);
    for index in 0..count {
        body.push_str(&paragraph(&format!("Row {index}")));
    }
    document(&body)
}

/// A paragraph loop over an object array.
fn paragraph_loop() -> Vec<u8> {
    let mut body = String::new();
    body.push_str(&paragraph("{% for item in items %}"));
    body.push_str(&paragraph("{{item.name}} x {{item.qty}}"));
    body.push_str(&paragraph("{% endfor %}"));
    document(&body)
}

/// A table row loop whose markers and body each own a row.
fn table_loop() -> Vec<u8> {
    let body = concat!(
        "<w:tbl>",
        "<w:tr><w:tc>",
        "<w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p>",
        "</w:tc><w:tc><w:p></w:p></w:tc></w:tr>",
        "<w:tr><w:tc>",
        "<w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p>",
        "</w:tc><w:tc>",
        "<w:p><w:r><w:t>{{item.qty}}</w:t></w:r></w:p>",
        "</w:tc></w:tr>",
        "<w:tr><w:tc>",
        "<w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>",
        "</w:tc><w:tc><w:p></w:p></w:tc></w:tr>",
        "</w:tbl>",
    );
    document(body)
}

/// A context with `count` loop items.
fn loop_context(count: usize) -> Value {
    let items: Vec<Value> = (0..count)
        .map(|index| json!({ "name": format!("Item {index}"), "qty": index % 10 }))
        .collect();
    json!({ "items": items })
}

/// Read `word/document.xml` back out of a rendered package.
fn document_xml(rendered: &RenderedDocument) -> String {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(rendered.as_bytes())).expect("output must be a ZIP");
    let mut file = archive
        .by_name("word/document.xml")
        .expect("output must contain word/document.xml");
    let mut xml = String::new();
    file.read_to_string(&mut xml).expect("part must be UTF-8");
    xml
}

/// Fail the benchmark run if the fixture does not produce the work it measures.
///
/// A benchmark that silently renders nothing still reports a number, so the
/// setup compares the block count and the last value before timing anything.
fn assert_block_count(rendered: &RenderedDocument, unit: &str, expected: usize) {
    let xml = document_xml(rendered);
    assert_eq!(
        xml.matches(unit).count(),
        expected,
        "expected {expected} {unit} blocks in the rendered document"
    );
    assert!(
        xml.contains(&format!("Item {}", expected - 1)),
        "the last loop item must be rendered"
    );
}

/// Parsing and template binding.
fn bench_load(c: &mut Criterion) {
    let mut group = c.benchmark_group("load");
    group.throughput(Throughput::Elements(PLACEHOLDER_COUNT as u64));
    group.sample_size(20);
    group.measurement_time(Duration::from_secs(3));

    let templated = placeholders(PLACEHOLDER_COUNT);
    group.bench_function("10k placeholders", |b| {
        b.iter(|| black_box(load(black_box(&templated))));
    });

    let untouched = plain(PLACEHOLDER_COUNT);
    group.bench_function("10k plain paragraphs", |b| {
        b.iter(|| black_box(load(black_box(&untouched))));
    });

    group.finish();
}

/// Evaluating a loaded template and writing the result package.
fn bench_render(c: &mut Criterion) {
    let mut group = c.benchmark_group("render");
    group.throughput(Throughput::Elements(PLACEHOLDER_COUNT as u64));
    group.sample_size(20);
    group.measurement_time(Duration::from_secs(3));

    let context = json!({ "value": "hello" });

    let templated = load(&placeholders(PLACEHOLDER_COUNT));
    group.bench_function("10k placeholders", |b| {
        b.iter(|| {
            black_box(
                templated
                    .render(black_box(&context))
                    .expect("benchmark render must succeed"),
            )
        });
    });

    let untouched = load(&plain(PLACEHOLDER_COUNT));
    group.bench_function("10k plain paragraphs", |b| {
        b.iter(|| {
            black_box(
                untouched
                    .render(black_box(&context))
                    .expect("benchmark render must succeed"),
            )
        });
    });

    group.finish();
}

/// Block duplication through the two placement paths.
fn bench_loop(c: &mut Criterion) {
    let mut group = c.benchmark_group("loop");
    group.throughput(Throughput::Elements(LOOP_ITEMS as u64));
    group.sample_size(20);
    group.measurement_time(Duration::from_secs(3));

    let context = loop_context(LOOP_ITEMS);

    let paragraph_template = load(&paragraph_loop());
    let paragraph_output = paragraph_template
        .render(&context)
        .expect("benchmark render must succeed");
    assert_block_count(&paragraph_output, "<w:p>", LOOP_ITEMS);
    group.bench_function("paragraph 1k items", |b| {
        b.iter(|| {
            black_box(
                paragraph_template
                    .render(black_box(&context))
                    .expect("benchmark render must succeed"),
            )
        });
    });

    let table_template = load(&table_loop());
    let table_output = table_template
        .render(&context)
        .expect("benchmark render must succeed");
    assert_block_count(&table_output, "<w:tr>", LOOP_ITEMS);
    group.bench_function("table row 1k items", |b| {
        b.iter(|| {
            black_box(
                table_template
                    .render(black_box(&context))
                    .expect("benchmark render must succeed"),
            )
        });
    });

    group.finish();
}

criterion_group!(benches, bench_load, bench_render, bench_loop);
criterion_main!(benches);
