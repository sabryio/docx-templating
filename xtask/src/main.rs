//! Repository tooling.
//!
//! Run the tasks from the repository root:
//!
//! ```shell
//! cargo xtask gen-fixtures
//! cargo xtask gen-examples
//! ```
//!
//! The generators live here instead of `src/bin` so the published crate has no
//! binary targets. crates.io advertises `cargo install` for any package that
//! ships a binary, and these tools only make sense inside a clone: they write
//! into `tests/fixtures/` and `examples/input/` relative to the working
//! directory.

use std::process::ExitCode;

mod gen_examples;
mod gen_fixtures;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("gen-fixtures") => {
            gen_fixtures::run();
            ExitCode::SUCCESS
        }
        Some("gen-examples") => {
            gen_examples::run();
            ExitCode::SUCCESS
        }
        Some(unknown) => {
            eprintln!("unknown task '{unknown}'");
            usage();
            ExitCode::FAILURE
        }
        None => {
            usage();
            ExitCode::FAILURE
        }
    }
}

/// Print the accepted task names.
fn usage() {
    eprintln!("usage: cargo xtask <gen-fixtures|gen-examples>");
}
