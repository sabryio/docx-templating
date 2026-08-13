# docx-templater

A Rust library for generating Microsoft Word documents (`.docx`) from templates with variable placeholders, conditional sections, and loops.

## ⚠️ Status: Under Active Development

**Current Version:** 0.0.1 (Phase 5 complete — Inline Variable Replacement MVP)

This library is in early development. The API is not yet stable and features are being implemented according to the [specification](SPECIFICATION.md).

### Implementation Progress

- ✅ **Phase 0:** Engineering Baseline
- ✅ **Phase 1:** Package Foundation (ZIP/OPC handling)
- ✅ **Phase 2:** XML Text Normalization
- ✅ **Phase 3:** Template Syntax Parser
- ✅ **Phase 4:** Context and Data Lookup
- ✅ **Phase 5:** Inline Variable Replacement → **v0.1.0 MVP**
- ⬜ **Phase 6:** Conditionals (v0.2.0)
- ⬜ **Phase 7:** Loops (v0.3.0)

## Planned Features

- **Conditionals:** `{% if condition %} ... {% else %} ... {% endif %}`
- **Loops:** `{% for item in items %} ... {% endfor %}`
- **Multi-part processing:** Headers, footers, footnotes

## Usage

```rust
use docx_templater::Template;
use serde_json::json;

let data = json!({
    "user": {
        "name": "Ada Lovelace"
    }
});

let output = Template::from_path("template.docx")?
    .render(data)?;

output.write_to_file("output.docx")?;
```

### Missing Value Policy

Control what happens when a variable path is not found in the context:

```rust
use docx_templater::{Template, TemplateOptions, MissingValuePolicy};

let template = Template::from_path("template.docx")?
    .with_options(TemplateOptions::default()
        .missing_value_policy(MissingValuePolicy::Empty)); // or Error (default), KeepPlaceholder
```

## What's Built So Far

### Phase 1 — Package Foundation

- Load `.docx` files from path, reader, or bytes via `ZipPackageSource`
- Write `.docx` files to path, writer, or bytes via `ZipPackageWriter`
- In-memory package source (`InMemoryPackageSource`) for testing
- DOCX structural validation (required parts: `[Content_Types].xml`, `_rels/.rels`, `word/document.xml`)
- Path traversal protection on all ZIP entry names
- Decompression bomb guard

### Phase 2 — XML Text Normalization

- `TextPlane` abstraction: reconstructs logical text from fragmented `<w:t>` nodes
- Handles split placeholders — `{{user.` and `name}}` across separate runs are stitched into `{{user.name}}`
- `XmlNodeId` mapping: character offsets back to source XML nodes (paragraph-scoped)
- `apply_replacements()`: two-pass event-replay rewriter that substitutes text in `<w:t>` nodes while preserving all surrounding XML structure and formatting
- `xml:space="preserve"` applied automatically when replacement text has leading/trailing whitespace
- Full XML escaping on all user-supplied text (`<`, `>`, `&`, `"`, `'`)
- XML entity decoding (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`) via `Event::GeneralRef` handling
- Malformed XML detection (unclosed elements)

### Phase 3 — Template Syntax Parser

- AST types: `Node` (Text, Variable, If, For, Comment), `Expression` (Path, Not), `Path`, `PathSegment`
- `Span` type for source location tracking
- Single-pass winnow 1.0.4 parser (no separate lexer)
- Variable parsing: `{{name}}`, `{{user.name}}`, `{{items.0}}`, `{{.}}` (current item)
- Path expressions with field and index segments
- `not` expression support: `{{not active}}`
- Conditional blocks: `{% if condition %}...{% endif %}` with optional `{% else %}`
- Loop blocks: `{% for item in items %}...{% endfor %}`
- Comment nodes: `{# comment text #}`
- Nested block support (loops inside conditionals, etc.)
- Syntax error reporting with spans
- Snapshot testing with `insta` for AST verification (12 snapshots)
- Parser completely DOCX-independent (testable with plain strings)

### Phase 4 — Context and Data Lookup

- `Context` struct wrapping `serde_json::Value` with `from_json()` and `from_serialize()` constructors
- Path resolution: `context.resolve(&path)` traversing dot-notation and array-index paths
- Truthiness evaluation: `is_truthy()` per BR-020/BR-021 (falsy: `null`, `false`, `0`, `""`, `[]`, `{}`)
- Value-to-string conversion: `value_to_string()` for template insertion (rejects null/array/object)
- `TemplateOptions` with configurable `MissingValuePolicy` (Error / Empty / KeepPlaceholder)

### Phase 5 — Inline Variable Replacement (MVP)

- `Template<S: PackageSource>` with `from_path()`, `from_reader()`, `from_bytes()` constructors
- Parse-once at load time: AST parsed during construction, validated before first render
- `template.render(context)` → `RenderedDocument` (complete DOCX in memory)
- `RenderedDocument::write_to_file()`, `as_bytes()`, `into_bytes()`
- Offset-based `RenderPlan` keeps engine layer independent of XML/DOCX details
- Split-placeholder support: `{{user.` across multiple `<w:t>` nodes stitched correctly
- All replacement text XML-escaped automatically
- Bug fixed: winnow parser now uses `LocatingSlice` for correct forward-counting spans

## Architecture

The library is organized into four layers:

1. **Public API** — `Template`, `Context`, `RenderedDocument`
2. **Templating Layer** — Syntax parsing, AST, expression evaluation
3. **DOCX/XML Layer** — XML normalization, placeholder stitching, rewriting
4. **Package Layer** — ZIP/OPC reading, validation, writing

### Module Structure

```
src/
├── lib.rs                 # Public re-exports, crate docs
├── error.rs               # Top-level error types
├── options.rs             # TemplateOptions, MissingValuePolicy (Phase 5 ✅)
├── rendered.rs            # RenderedDocument output wrapper (Phase 5 ✅)
├── template.rs            # Template<S> orchestration, loading, render() (Phase 5 ✅)
├── context.rs             # Context and path resolution (Phase 4 ✅)
├── package/               # ZIP/OPC package handling (Phase 1 ✅)
│   ├── source.rs          # PackageSource trait
│   ├── writer.rs          # PackageWriter trait
│   ├── zip_source.rs      # ZipPackageSource
│   ├── zip_writer.rs      # ZipPackageWriter
│   ├── memory_source.rs   # InMemoryPackageSource
│   └── validation.rs      # Path traversal guards
├── docx/                  # DOCX-specific knowledge (Phase 1 ✅)
│   ├── parts.rs           # Part name constants and matchers
│   └── validate.rs        # Structural validation
├── xml/                   # XML processing (Phase 2 ✅)
│   ├── names.rs           # Word XML namespace constants
│   ├── escape.rs          # XML escaping utilities
│   ├── text_plane.rs      # TextPlane, TextFragment, XmlNodeId
│   ├── rewriter.rs        # apply_replacements() two-pass rewriter
│   └── normalize.rs       # Whitespace normalization (Phase 6+ stub)
├── syntax/                # Template syntax parser (Phase 3 ✅)
│   ├── ast.rs             # AST node definitions
│   ├── span.rs            # Source location tracking
│   ├── parser.rs          # winnow 1.0.4 parser (LocatingSlice for correct spans)
│   └── snapshots/         # insta snapshot tests (12 snapshots)
├── engine/                # Template evaluation (Phases 4-5 ✅)
│   ├── path.rs            # Path resolution through JSON
│   ├── truthiness.rs      # Boolean coercion for conditionals
│   ├── conversion.rs      # Value-to-string formatting
│   ├── evaluator.rs       # AST → RenderPlan evaluation
│   └── plan.rs            # RenderPlan, TextReplacement types
└── render/                # XML mutation (Phase 5 ✅)
    └── mod.rs             # Phase 6+ block/paragraph rendering (stub)
```

## Development

### Prerequisites

- Rust 2021 edition or later
- Cargo

### Building

```bash
cargo build
```

### Running Tests

```bash
cargo test --all-features
```

### Quality Checks

```bash
# Format
cargo fmt

# Lint (warnings are errors)
cargo clippy --all-targets --all-features -- -D warnings

# Documentation
cargo doc --no-deps --open
```

## Documentation

- **[SPECIFICATION.md](SPECIFICATION.md)** — Complete product specification with user stories and business rules
- **[CHANGELOG.md](CHANGELOG.md)** — Version history

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option.
