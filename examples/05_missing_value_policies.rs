//! # Missing Value Policies
//!
//! Renders the same template three times with a **partial** context
//! (`company` is absent), once per `MissingValuePolicy`.
//!
//! - `Error` (default) — render returns `Err`; prints the error message.
//! - `Empty`           — missing variable becomes an empty string.
//! - `KeepPlaceholder` — missing variable keeps its `{{company}}` syntax.
//!
//! **First run:** `cargo run --bin gen-examples`
//! **Then:** `cargo run --example 05_missing_value_policies`

use docx_templating::{MissingValuePolicy, Template, TemplateOptions};
use serde_json::json;
use std::path::Path;

fn main() {
    let out_dir = Path::new("examples/output");
    std::fs::create_dir_all(out_dir).expect("create output dir");

    // Context: `name` present, `company` intentionally absent.
    let context = json!({ "name": "Ada" });

    // ── Policy 1: Error (default) ────────────────────────────────────────────
    {
        let template = Template::from_path("examples/input/missing-value.docx")
            .expect("template not found — run `cargo run --bin gen-examples` first");
        match template.render(context.clone()) {
            Ok(_) => println!("[Error policy] Unexpectedly succeeded"),
            Err(e) => println!("[Error policy] Correctly returned Err: {e}"),
        }
    }

    // ── Policy 2: Empty ──────────────────────────────────────────────────────
    {
        let template = Template::from_path("examples/input/missing-value.docx")
            .expect("load")
            .with_options(
                TemplateOptions::default().missing_value_policy(MissingValuePolicy::Empty),
            );
        let rendered = template.render(context.clone()).expect("render");
        let path = out_dir.join("missing-empty.docx");
        rendered.write_to_file(&path).expect("write");
        println!(
            "[Empty policy] Written: {} — 'company' renders as blank",
            path.display()
        );
    }

    // ── Policy 3: KeepPlaceholder ────────────────────────────────────────────
    {
        let template = Template::from_path("examples/input/missing-value.docx")
            .expect("load")
            .with_options(
                TemplateOptions::default()
                    .missing_value_policy(MissingValuePolicy::KeepPlaceholder),
            );
        let rendered = template.render(context).expect("render");
        let path = Path::new("examples/output").join("missing-keep.docx");
        rendered.write_to_file(&path).expect("write");
        println!(
            "[KeepPlaceholder] Written: {} — '{{{{company}}}}' preserved",
            path.display()
        );
    }
}
