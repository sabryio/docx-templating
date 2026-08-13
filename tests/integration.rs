//! Integration tests for docx-templater.
//!
//! These tests exercise the public API surface end-to-end, using the
//! test fixture helpers in `tests/common/`.

mod common;

use docx_templater::docx::validate_package;
use docx_templater::package::{
    InMemoryPackageSource, PackageSource, PackageWriter, ZipPackageSource, ZipPackageWriter,
};

#[test]
fn smoke_test() {
    // Verify the crate compiles and basic types are accessible
    let _ = docx_templater::package::InMemoryPackageSource::new();
}

// ── Package layer ─────────────────────────────────────────────────────────────

#[test]
fn in_memory_source_round_trip() {
    let mut src = InMemoryPackageSource::new();
    src.add_part("[Content_Types].xml", b"<ct/>".to_vec());
    src.add_part("_rels/.rels", b"<rels/>".to_vec());
    src.add_part("word/document.xml", b"<doc/>".to_vec());

    let names = src.part_names().unwrap();
    assert_eq!(names.len(), 3);

    let doc = src.read_part("word/document.xml").unwrap().unwrap();
    assert_eq!(doc, b"<doc/>");

    assert!(src.contains_part("[Content_Types].xml").unwrap());
    assert!(!src.contains_part("word/missing.xml").unwrap());
}

#[test]
fn zip_round_trip_all_parts_preserved() {
    // Write a minimal DOCX into memory
    let cursor = std::io::Cursor::new(Vec::new());
    let mut writer = ZipPackageWriter::new(cursor);
    writer.write_part("[Content_Types].xml", b"<ct/>").unwrap();
    writer.write_part("_rels/.rels", b"<rels/>").unwrap();
    writer.write_part("word/document.xml", b"<doc/>").unwrap();
    writer.write_part("word/styles.xml", b"<styles/>").unwrap();
    let cursor = writer.finish_into_inner().unwrap();

    // Re-read it
    let src = ZipPackageSource::from_bytes(cursor.into_inner()).unwrap();
    let names = src.part_names().unwrap();
    assert_eq!(names.len(), 4);
    assert_eq!(
        src.read_part("word/document.xml").unwrap().unwrap(),
        b"<doc/>"
    );
    assert_eq!(
        src.read_part("word/styles.xml").unwrap().unwrap(),
        b"<styles/>"
    );
}

#[test]
fn zip_copy_part_preserves_content() {
    // Source
    let mut mem = InMemoryPackageSource::new();
    mem.add_part("[Content_Types].xml", b"<ct/>".to_vec());
    mem.add_part("_rels/.rels", b"<rels/>".to_vec());
    mem.add_part("word/document.xml", b"<original/>".to_vec());

    // Write via copy_part
    let cursor = std::io::Cursor::new(Vec::new());
    let mut writer = ZipPackageWriter::new(cursor);
    for name in mem.part_names().unwrap() {
        writer.copy_part(&mem, &name).unwrap();
    }
    let cursor = writer.finish_into_inner().unwrap();

    // Verify
    let src = ZipPackageSource::from_bytes(cursor.into_inner()).unwrap();
    assert_eq!(
        src.read_part("word/document.xml").unwrap().unwrap(),
        b"<original/>"
    );
}

#[test]
fn corrupt_zip_returns_error() {
    let bad_bytes = common::load_fixture("package/corrupt-zip.bin");
    let result = ZipPackageSource::from_bytes(bad_bytes);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("malformed"));
}

// ── DOCX validation ───────────────────────────────────────────────────────────

#[test]
fn validate_package_passes_for_minimal_parts() {
    let parts = vec![
        "[Content_Types].xml".to_owned(),
        "_rels/.rels".to_owned(),
        "word/document.xml".to_owned(),
    ];
    assert!(validate_package(&parts).is_ok());
}

#[test]
fn validate_package_fails_when_document_missing() {
    let parts = vec!["[Content_Types].xml".to_owned(), "_rels/.rels".to_owned()];
    let err = validate_package(&parts).unwrap_err();
    assert!(err.to_string().contains("word/document.xml"));
}

// ── Path traversal ────────────────────────────────────────────────────────────

#[test]
fn write_part_rejects_path_traversal() {
    let cursor = std::io::Cursor::new(Vec::new());
    let mut writer = ZipPackageWriter::new(cursor);
    let result = writer.write_part("../evil.xml", b"bad");
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("unsupported ZIP entry"));
}
