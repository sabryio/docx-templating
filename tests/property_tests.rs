//! Property-based fuzz tests using proptest.
//!
//! Each group asserts that library functions never panic on arbitrary inputs —
//! they may return `Ok` or a structured `Err`, but must never unwind.
//!
//! Groups:
//! - **Parser**: template binding on random printable strings with template syntax noise
//! - **Document XML**: the loader on valid and malformed XML fragments
//! - **ZIP loader**: `ZipPackageSource::from_bytes` on arbitrary byte slices
//! - **Path resolver**: `Context::from_json` + rendering on arbitrary JSON + path strings

mod common;

use docx_templating::{Context, package::ZipPackageSource};
use proptest::prelude::*;
use serde_json::Value;

/// Wrap arbitrary text in a minimal `word/document.xml`.
///
/// The text is XML escaped, so the document stays well formed and binding sees
/// the original characters.
fn document_with_text(text: &str) -> Vec<u8> {
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t xml:space="preserve">{escaped}</w:t></w:r></w:p></w:body></w:document>"#
    )
    .into_bytes()
}

// ---------------------------------------------------------------------------
// T006 — Parser: parse_template never panics
// ---------------------------------------------------------------------------

/// Generates printable ASCII strings (32–126) of length 0–512.
fn arbitrary_printable_string() -> impl Strategy<Value = String> {
    prop::collection::vec(32u8..=126u8, 0..512).prop_map(|bytes| String::from_utf8(bytes).unwrap())
}

/// Injects random template-like noise (`{{`, `}}`, `{%`, `%}`) into a base string.
fn arbitrary_template_string() -> impl Strategy<Value = String> {
    (
        arbitrary_printable_string(),
        prop::collection::vec(0u8..4u8, 0..20),
    )
        .prop_map(|(mut base, insertions)| {
            let noise = ["{{", "}}", "{%", "%}"];
            // Insert noise tokens at pseudo-random positions derived from the
            // insertion bytes — deterministic given the same seed.
            let mut pos = 0usize;
            for byte in insertions {
                let token = noise[byte as usize % noise.len()];
                let insert_at = pos.min(base.len());
                base.insert_str(insert_at, token);
                pos = (pos + token.len() + 3).min(base.len());
            }
            base
        })
}

proptest! {
    /// Template binding must never panic on arbitrary printable input. It may
    /// return `Ok(_)` or a typed `Err(_)`, but must not unwind.
    #[test]
    fn parser_never_panics(input in arbitrary_template_string()) {
        let _ = common::template_from_document_xml(&document_with_text(&input));
    }

    /// Strings with no `{{` or `{%` delimiters always bind successfully — they
    /// are treated as plain text nodes.
    #[test]
    fn plain_text_always_parses(input in arbitrary_printable_string()) {
        // Strip any accidental `{` or `%` from the generated string so it
        // contains no delimiter characters at all.
        let clean: String = input.chars().filter(|&c| c != '{' && c != '}' && c != '%').collect();
        prop_assert!(common::template_from_document_xml(&document_with_text(&clean)).is_ok());
    }
}

// ---------------------------------------------------------------------------
// T007 — Document XML: the loader never panics
// ---------------------------------------------------------------------------

/// Generates valid minimal XML fragments (always well-formed and free of
/// template syntax, so binding succeeds).
fn arbitrary_xml_fragment() -> impl Strategy<Value = Vec<u8>> {
    // Use a small vocabulary of valid Word-like XML fragments.
    prop_oneof![
        Just(br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>"#.to_vec()),
        Just(br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body></w:body></w:document>"#.to_vec()),
        arbitrary_printable_string().prop_map(|s| {
            let safe: String = s
                .chars()
                .filter(|&c| c != '{' && c != '}' && c != '%')
                .collect();
            document_with_text(&safe)
        }),
    ]
}

/// Generates arbitrary byte slices (may not be valid XML at all).
fn arbitrary_bytes(max_len: usize) -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..max_len)
}

proptest! {
    /// Valid document XML must always load into a template.
    #[test]
    fn document_xml_valid_loads(xml in arbitrary_xml_fragment()) {
        prop_assert!(common::template_from_document_xml(&xml).is_ok());
    }

    /// Arbitrary bytes must never make the loader panic — it may return `Ok`
    /// or a typed `Err`, but must not unwind.
    #[test]
    fn document_loader_never_panics(input in arbitrary_bytes(1024)) {
        let _ = common::template_from_document_xml(&input);
    }
}

// ---------------------------------------------------------------------------
// T008a — ZIP loader: ZipPackageSource::from_bytes never panics
// ---------------------------------------------------------------------------

proptest! {
    /// `ZipPackageSource::from_bytes` on arbitrary bytes must never panic.
    #[test]
    fn zip_loader_never_panics(input in arbitrary_bytes(4096)) {
        let _ = ZipPackageSource::from_bytes(input);
    }
}

// ---------------------------------------------------------------------------
// T008b — Path resolver: Context resolution never panics
// ---------------------------------------------------------------------------

/// Generates a simple JSON value (depth ≤ 2, no giant arrays).
fn arbitrary_json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| Value::Number(n.into())),
        arbitrary_printable_string().prop_map(Value::String),
    ];

    leaf.prop_recursive(2, 8, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::hash_map(arbitrary_printable_string(), inner, 0..4)
                .prop_map(|m| Value::Object(m.into_iter().collect())),
        ]
    })
}

/// Generates dot-separated path strings: `"a"`, `"a.b"`, `"a.0.c"`, etc.
fn arbitrary_path_string() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            "[a-z_][a-z0-9_]{0,8}".prop_map(|s: String| s),
            (0u32..10u32).prop_map(|n| n.to_string()),
        ],
        1..5,
    )
    .prop_map(|parts| parts.join("."))
}

proptest! {
    /// Path resolution on arbitrary JSON + path strings must never panic.
    #[test]
    fn path_resolver_never_panics(
        value in arbitrary_json_value(),
        path in arbitrary_path_string(),
    ) {
        let ctx = Context::from_json(value);
        // Drive resolution through the public Template API: bind a single
        // placeholder, then render it against the arbitrary value.
        let template_str = format!("{{{{{}}}}}", path);
        let template = common::template_from_document_xml(&document_with_text(&template_str))
            .expect("a single placeholder must bind");
        // Rendering may fail on a type mismatch or a missing value; it must
        // never panic.
        let _ = template.render(ctx);
    }
}
