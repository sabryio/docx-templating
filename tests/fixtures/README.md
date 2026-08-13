# Test Fixtures

This directory contains test DOCX files and associated context JSON files used in integration tests.

## Structure

- `package/` - Package validation tests (Phase 1)
- `inline/` - Inline variable replacement tests (Phase 5)
- `conditional/` - Conditional rendering tests (Phase 6)
- `loop/` - Loop rendering tests (Phase 7)
- `table/` - Table loop tests (Phase 8)

## Creating Fixtures

Fixture DOCX files should be:
1. Created in Microsoft Word or LibreOffice
2. Contain template syntax (e.g., `{{variable}}`, `{% if %}`)
3. Be as minimal as possible to test specific features
4. Have corresponding `.json` files with test context data

## Naming Convention

- `<feature>-<scenario>.docx` - Template file
- `<feature>-<scenario>.json` - Context data
- `<feature>-<scenario>.expected.xml` - Expected output (optional, for golden tests)
