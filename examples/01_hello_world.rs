//! # Hello World
//!
//! The simplest possible docx-templating example.
//! Loads a one-paragraph template and substitutes `{{name}}`.
//!
//! `docx_templating::render` loads and renders in one call. Use
//! `Template::from_path` instead when the same template is rendered more than
//! once, because loading is the expensive step.
//!
//! **First run:** generate the template file:
//! ```shell
//! cargo run --bin gen-examples
//! ```
//!
//! **Then run this example:**
//! ```shell
//! cargo run --example 01_hello_world
//! ```

use serde_json::json;
use std::path::Path;

fn main() {
    // Load the pre-built template from examples/input/ and render it in one
    // call. Run `cargo run --bin gen-examples` first to create the template.
    let rendered = docx_templating::render(
        "examples/input/hello-world.docx",
        json!({ "name": "Ada Lovelace" }),
    )
    .expect("template not found or render failed. Run `cargo run --bin gen-examples` first.");

    let out_dir = Path::new("examples/output");
    let out_path = out_dir.join("hello-world.docx");
    rendered.write_to_file(&out_path).expect("write");

    println!("Written: {}", out_path.display());
}
