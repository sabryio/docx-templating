//! # Hello World
//!
//! The simplest possible docx-templater example.
//! Loads a one-paragraph template and substitutes `{{name}}`.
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

use docx_templater::Template;
use serde_json::json;
use std::path::Path;

fn main() {
    // Load the pre-built template from examples/input/.
    let template = Template::from_path("examples/input/hello-world.docx")
        .expect("template not found — run `cargo run --bin gen-examples` first");

    let rendered = template
        .render(json!({ "name": "Ada Lovelace" }))
        .expect("render");

    let out_dir = Path::new("examples/output");
    let out_path = out_dir.join("hello-world.docx");
    rendered.write_to_file(&out_path).expect("write");

    println!("Written: {}", out_path.display());
}
