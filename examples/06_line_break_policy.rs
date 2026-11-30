//! # Line Break Policy
//!
//! Renders the same multi-line address value with both `LineBreakPolicy`
//! variants so you can compare the output side-by-side.
//!
//! - `InsertWordBreak` — one paragraph, soft `<w:br/>` between lines.
//! - `SplitParagraph`  — three separate `<w:p>` elements, one per line.
//!
//! **First run:** `cargo run --bin gen-examples`
//! **Then:** `cargo run --example 06_line_break_policy`

use docx_templating::{LineBreakPolicy, Template, TemplateOptions};
use serde_json::json;
use std::path::Path;

fn main() {
    let out_dir = Path::new("examples/output");

    let context = json!({
        "address": "742 Evergreen Terrace\nSpringfield, IL 62701\nUnited States"
    });

    // ── InsertWordBreak (default) ────────────────────────────────────────────
    {
        let template = Template::from_path("examples/input/line-break.docx")
            .expect("template not found — run `cargo run --bin gen-examples` first")
            .with_options(
                TemplateOptions::default().line_break_policy(LineBreakPolicy::InsertWordBreak),
            );
        let path = out_dir.join("linebreak-word.docx");
        template
            .render(context.clone())
            .expect("render")
            .write_to_file(&path)
            .expect("write");
        println!("[InsertWordBreak] Written: {}", path.display());
    }

    // ── SplitParagraph ───────────────────────────────────────────────────────
    {
        let template = Template::from_path("examples/input/line-break.docx")
            .expect("load")
            .with_options(
                TemplateOptions::default().line_break_policy(LineBreakPolicy::SplitParagraph),
            );
        let path = out_dir.join("linebreak-split.docx");
        template
            .render(context)
            .expect("render")
            .write_to_file(&path)
            .expect("write");
        println!("[SplitParagraph]  Written: {}", path.display());
    }
}
