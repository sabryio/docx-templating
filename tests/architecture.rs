//! Architecture fitness functions.
//!
//! These tests enforce the dependency rule from the document model pipeline
//! spec. The domain may not touch infrastructure, and adapters may not touch
//! the public API. They run with `cargo test`, so a violation fails the build.

use std::fs;
use std::path::{Path, PathBuf};

/// Collect every `.rs` file under `dir`.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }
    out
}

/// Strip line comments so a doc comment that names a forbidden crate does not
/// trip the check.
fn code_lines(source: &str) -> String {
    source
        .lines()
        .map(|line| match line.find("//") {
            Some(index) => &line[..index],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_no_forbidden(root: &Path, forbidden: &[&str]) {
    let mut checked = 0usize;
    for file in rust_files(root) {
        let source = fs::read_to_string(&file).expect("read source file");
        let code = code_lines(&source);
        for needle in forbidden {
            assert!(
                !code.contains(needle),
                "{} must not reference `{}`",
                file.display(),
                needle
            );
        }
        checked += 1;
    }
    assert!(checked > 0, "no Rust files found under {}", root.display());
}

#[test]
fn domain_has_no_infrastructure_imports() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/domain");
    assert_no_forbidden(
        &root,
        &[
            "quick_xml",
            "zip::",
            "std::fs",
            "std::io",
            "crate::adapters",
            "crate::api",
        ],
    );
}

#[test]
fn adapters_do_not_reach_into_the_api() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/adapters");
    assert_no_forbidden(&root, &["crate::api"]);
}

#[test]
fn internal_modules_are_private() {
    let lib = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"))
        .expect("read lib.rs");
    let code = code_lines(&lib);

    for module in ["domain", "adapters", "engine", "render", "xml", "syntax"] {
        let public = format!("pub mod {module}");
        assert!(
            !code.contains(&public),
            "lib.rs must not declare `{public}`; it is an internal module"
        );
    }

    for module in ["docx", "error", "package"] {
        let public = format!("pub mod {module}");
        assert!(
            code.contains(&public),
            "lib.rs must keep `{public}` public because the public API exposes it"
        );
    }
}
