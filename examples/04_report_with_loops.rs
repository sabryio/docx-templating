//! # Monthly Report — Nested Objects and Paragraph Loops
//!
//! Generates a monthly operations report with a `{% for %}` loop over
//! departments, nested field access, and an inner primitive-array loop
//! using `{{.}}`.
//!
//! **First run:** `cargo run --bin gen-examples`
//! **Then:** `cargo run --example 04_report_with_loops`

use docx_templating::Template;
use serde_json::json;
use std::path::Path;

fn main() {
    let template = Template::from_path("examples/input/report.docx")
        .expect("template not found — run `cargo run --bin gen-examples` first");

    let context = json!({
        "month": "August 2026",
        "company": "Acme Corp",
        "departments": [
            {
                "name": "Engineering",
                "head": "Grace Hopper",
                "headcount": "12",
                "highlights": [
                    "Shipped v0.8.0 of docx-templating",
                    "Zero production incidents",
                    "3 new hires onboarded"
                ]
            },
            {
                "name": "Product",
                "head": "Ada Lovelace",
                "headcount": "5",
                "highlights": [
                    "Completed Q3 roadmap planning",
                    "Launched beta programme with 20 customers"
                ]
            },
            {
                "name": "Operations",
                "head": "Alan Turing",
                "headcount": "8",
                "highlights": [
                    "Reduced infrastructure cost by 15%",
                    "Completed SOC 2 Type II audit"
                ]
            }
        ]
    });

    let rendered = template.render(context).expect("render");

    let out_dir = Path::new("examples/output");
    let out_path = out_dir.join("report.docx");
    rendered.write_to_file(&out_path).expect("write");

    println!("Written: {}", out_path.display());
}
