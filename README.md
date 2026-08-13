# docx-templater

A Rust library for generating Microsoft Word documents (`.docx`) from templates with variable placeholders, conditional sections, and loops.

## ⚠️ Status: Under Active Development

**Current Version:** 0.0.1 (Phase 0 - Engineering Baseline)

This library is in early development. The API is not yet stable and features are being implemented according to the [specification](SPECIFICATION.md).

### Implementation Progress

- ✅ **Phase 0:** Engineering Baseline (Current)
- ⬜ **Phase 1:** Package Foundation (ZIP/OPC handling)
- ⬜ **Phase 2:** XML Text Normalization
- ⬜ **Phase 3:** Template Syntax Parser
- ⬜ **Phase 4:** Context and Data Lookup
- ⬜ **Phase 5:** Inline Variable Replacement → **v0.1.0 MVP**

## Planned Features

- **Variable replacement:** `{{user.name}}` with nested path support
- **Conditionals:** `{% if condition %} ... {% else %} ... {% endif %}`
- **Loops:** `{% for item in items %} ... {% endfor %}`
- **Multi-part processing:** Headers, footers, footnotes
- **Safe XML handling:** Automatic escaping, no injection vulnerabilities

## Planned Usage (v0.1.0)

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

## Documentation

- **[SPECIFICATION.md](SPECIFICATION.md)** - Complete product specification with user stories

## Architecture

The library is organized into four layers:

1. **Public API** - `Template`, `Context`, `RenderedDocument`
2. **Templating Layer** - Syntax parsing, AST, expression evaluation
3. **DOCX/XML Layer** - XML normalization, placeholder stitching, rewriting
4. **Package Layer** - ZIP/OPC reading, validation, writing

## Development

### Prerequisites

- Rust 2024 edition or later
- Cargo

### Building

```bash
cargo build
```

### Running Tests

```bash
cargo test
```

### Quality Checks

```bash
# Format
cargo fmt

# Lint
cargo clippy --all-targets --all-features

# Documentation
cargo doc --no-deps --open
```

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option.
