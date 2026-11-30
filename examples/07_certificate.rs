//! # Certificate / Diploma
//!
//! Generates a graduation certificate demonstrating:
//! - Automatic XML escaping (`&` in the student name).
//! - Conditional honours clause (`{% if with_honours %}`).
//! - `preserve_whitespace(false)` — lets Word normalise edge spacing.
//!
//! **First run:** `cargo run --bin gen-examples`
//! **Then:** `cargo run --example 07_certificate`

use docx_templating::{Template, TemplateOptions};
use serde_json::json;
use std::path::Path;

fn main() {
    // preserve_whitespace(false): suppress xml:space="preserve" on replacement
    // nodes and let Word apply its own whitespace normalisation.
    let template = Template::from_path("examples/input/certificate.docx")
        .expect("template not found — run `cargo run --bin gen-examples` first")
        .with_options(TemplateOptions::default().preserve_whitespace(false));

    // The student name contains `&` — escaped automatically to `&amp;` in XML.
    let context = json!({
        "student_name": "Jane O'Brien & Associates Ltd",
        "course": "Advanced Rust Programming",
        "date": "14 August 2026",
        "with_honours": true,
        "honours_text": "with Distinction"
    });

    let rendered = template.render(context).expect("render");

    let out_dir = Path::new("examples/output");
    let out_path = out_dir.join("certificate.docx");
    rendered.write_to_file(&out_path).expect("write");

    println!("Written: {}", out_path.display());
    println!("Note: '&' in the student name is automatically escaped in XML.");
}
