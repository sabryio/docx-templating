# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Initial project structure and engineering baseline
- Module skeleton for all layers (package, docx, xml, syntax, engine, render)
- Error type hierarchy with thiserror (inner detail propagated through display)
- Core dependencies: zip, quick-xml, serde, serde_json, winnow
- Test infrastructure with fixture system
- Documentation: README, SPECIFICATION, CHANGELOG

### Phase 1 - Package Foundation (Complete)

- ✅ `PackageSource` trait — abstract read access
- ✅ `PackageWriter` trait — abstract write access
- ✅ `InMemoryPackageSource` — HashMap-backed source for tests
- ✅ `ZipPackageSource` — file/reader-backed ZIP source
- ✅ `ZipPackageWriter` — ZIP output with Deflate compression
- ✅ Path traversal protection (`is_safe_part_name`, `validate_part_name`)
- ✅ DOCX part constants and package validation
- ✅ Round-trip integration test
- **Tests:** 52 unit + 8 integration + 2 doc = 62 passing

### Phase 0 - Engineering Baseline (Complete)

- ✅ Cargo.toml configured with dependencies
- ✅ Library crate structure (`lib.rs` with module declarations)
- ✅ Error types defined (top-level + domain-specific)
- ✅ Module stubs created for all layers
- ✅ Test infrastructure with fixtures
- ✅ Basic configuration (rustfmt.toml)
- ✅ Documentation files (README, CHANGELOG)

## [0.0.1] - 2026-08-13

### Added

- Initial repository setup
- Phase 0 engineering baseline in progress
