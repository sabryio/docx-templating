# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.0.0] - 2026-11-30

### Stable release

The first stable release. The public API is unchanged from `1.0.0-rc.1`; this version adds documentation, benchmarks and two packaging fixes:

- Loop metadata (`@index`, `@first`, `@last`) and the named loop variable are now documented.
- A Criterion benchmark suite and a Performance section with measured numbers.
- The published crate no longer ships the fixture generators, so crates.io no longer advertises `cargo install` for a library.

### Fixed: the published crate no longer ships binaries

- ✅ **No `cargo install` for a library.** crates.io advertises `cargo install docx-templating` because the package declared two binary targets, `gen-fixtures` and `gen-examples`. Both moved to a private `xtask` package with `publish = false`, so the published crate now has one library target and no others. Run them with `cargo xtask gen-fixtures` and `cargo xtask gen-examples` from the repository root.
- **Packaging:** `xtask/` is excluded from the published package, and the fuzz crate is excluded from the workspace. This takes effect with this release, because `1.0.0-rc.1` is immutable.

### Added: benchmarks

- ✅ **A Criterion benchmark suite.** `benches/pipeline.rs` measures three stages in three groups: `load` parses and binds a package, `render` evaluates a loaded template and writes the result package, and `loop` duplicates blocks through a paragraph loop and a table row loop. Each loop fixture is checked against the expected block count and last item before timing, so a broken fixture fails the run.
- ✅ **Numbers in the README.** The new Performance section lists the measured times and throughputs, the machine they came from, and a note about variance on a shared host.

### Documented: loop metadata and the current item

- ✅ **Loop metadata is documented.** `{{@index}}`, `{{@first}}` and `{{@last}}` are described in the README with examples for numbering, separators and conditions.
- ✅ **The named loop variable is documented.** `{{item}}` and `{{.}}` both refer to the current element when the array holds primitives, and the README now explains when to use each form.
- **Specification:** BR-012 now covers the named loop variable and the object caveat, and the new BR-044 defines the metadata values and their errors.
- **Tests:** two evaluator tests cover a named primitive element and metadata used inside a condition.

## [1.0.0-rc.1] - 2026-11-30

### Release candidate

- ✅ **License files added.** `LICENSE-MIT` and `LICENSE-APACHE` now ship with the crate, so the links in the README and the `license = "MIT OR Apache-2.0"` field both resolve.
- ✅ **Minimum supported Rust version is 1.89**, declared as `rust-version` and checked in CI.
- ✅ **Continuous integration added.** GitHub Actions runs format, Clippy with all features and with no default features, the full test suite on Linux and Windows, the documentation build with warnings denied, and the MSRV check.
- ✅ **Docs.rs metadata added** so the published documentation builds with every feature enabled.
- ✅ **Fuzz targets added.** `fuzz_document_xml` reads the input as `word/document.xml`, and `fuzz_package_bytes` reads it as a complete package and checks that rendered output stays loadable. A scheduled `Fuzz` workflow runs both, and CI builds them on every change.
- ✅ **The API is frozen for 1.0.** No breaking changes are planned between this release candidate and `1.0.0`.
- ✅ **The crate is now `docx-templating`.** The old name `docx-templater` is already taken on crates.io by an unrelated project, so nothing could be published under it. Imports become `docx_templating`, and the documentation URL becomes `docs.rs/docx-templating`. The GitHub repository is renamed to `sabryio/docx-templating` to match.

### Changed: Panic free indexing

- ✅ **The library no longer indexes or slices directly.** `clippy::indexing_slicing` is denied, so every direct index and slice on a collection or string was replaced with a checked access that reports an error or skips the entry. The parsing, binding, placement, plan and DOCX adapter code all follow the rule.
- **Tests:** the full suite passes unchanged. Test modules opt out of the lint explicitly, because panicking on an out of range index is fine in a test.

### Added: Else if chains

- ✅ **`{% elif %}` branches.** `{% if status == "open" %}Open{% elif status == "pending" %}Pending{% else %}Unknown{% endif %}` now works. Conditions run in order and the first true branch wins.
- ✅ **Every placement form.** Inline chains stay in one paragraph, and chains that span paragraphs or table rows remove every unused tag and branch with no empty lines or rows left behind.
- ✅ **Lazy branch selection.** A later branch is not evaluated once an earlier one wins, so a comparison or arithmetic expression that would fail on its own never runs.
- ✅ **Clear placement errors.** An `{% elif %}` without an open `if` reports `BindingError::UnexpectedTag`, and an `{% elif %}` after `{% else %}` reports `BindingError::MultipleTagsInBlock` when the template loads.
- **Tests:** parser unit tests for the chain shape, a new parser snapshot, and `tests/expressions.rs` cases for inline, multi-paragraph and table-row chains, nesting, arithmetic conditions, lazy evaluation and the error cases.

### Added: Arithmetic expressions

- ✅ **Arithmetic in placeholders and conditions.** `{{price * quantity}}`, `{{subtotal - discount}}`, `{{(price + tax) * 2}}` and `{% if price * quantity > 100 %}` now work with `+`, `-`, `*`, `/` and `%`.
- ✅ **The usual precedence, plus unary minus.** `*`, `/` and `%` bind tighter than `+` and `-`, parentheses override either, and a leading `-` negates a value as in `{{-balance}}`.
- ✅ **Integers stay exact.** Integer operands produce an integer result when the operation is exact, so `{{2 * 3}}` writes `6` and `{{10 / 4}}` writes `2.5`. Large integers keep full precision.
- ✅ **Filters apply to the whole result.** `{{price * quantity | fixed: 2}}` formats the product, and `{{(price | round: 2) * quantity}}` formats one operand before the arithmetic.
- ✅ **Typed arithmetic errors.** A string, boolean, array, object or missing value reports `RenderError::ArithmeticType`, division or remainder by zero reports `RenderError::DivisionByZero`, and an out of range result reports `RenderError::ArithmeticOverflow`. Each renders a help line in `Template::diagnostic`.
- **Tests:** `tests/arithmetic.rs` covers each operator, precedence, parentheses, unary minus, large integers, paths as operands, arithmetic in conditions, filters on results and operands, loops, and the error cases.

### Added: Number and date filters

- ✅ **Four number filters:** `round: 2` rounds half away from zero, `fixed: 2` writes exactly two decimal places as text, `thousands` groups the integer digits with an optional separator, and `percent: 1` multiplies by 100 and appends `%`. They accept JSON numbers and numeric strings and chain with the existing filters, as in `{{total | round: 2 | thousands}}`.
- ✅ **`date` formats with a `strftime` pattern.** `{{created_at | date: "%Y-%m-%d"}}` reads an ISO 8601 date, an ISO 8601 date and time, an instant with an offset, or a number of epoch seconds. A value without an offset is formatted as written, and epoch seconds are read in UTC.
- ✅ **`timezone` converts or attaches a zone.** `{{created_at | timezone: "Europe/Paris" | date: "%H:%M"}}` converts an instant to any IANA zone, or to the system zone with `"local"`. A value without an offset keeps its clock time and takes the target zone, so a local appointment does not shift.
- ✅ **Dates live behind the default `dates` feature.** `default-features = false` drops the dependency for callers that do not format dates. The number filters are always available.
- ✅ **Formatting mistakes are filter errors.** A value that is not a number, a date that cannot be parsed, an unknown zone, a count of decimal places above 15 and a pattern that needs a zone on a value without one all report `RenderError::FilterFailed` with a readable reason.
- **Tests:** `tests/format_filters.rs` covers each number filter, a numeric string, a chained number filter, a filter in a condition, ISO and naive and epoch dates, a cross zone conversion, a zone attached to a naive value, and the error cases.

### Added: Comparisons and boolean logic

- ✅ **Conditions compare values.** `{% if total > 100 %}`, `{% if status == "open" %}`, `{% if quantity <= 0 %}` and the other comparison operators work with paths, string, number, boolean and null literals, filtered values and parenthesized expressions.
- ✅ **Conditions combine expressions with `and`, `or` and `not`.** `{% if active and verified %}` and `{% if not (draft or revised) %}` read naturally, `not` binds tighter than `and`, `and` binds tighter than `or`, and parentheses override the order.
- ✅ **`and` and `or` short circuit**, so a comparison on the skipped side never runs. `{% if false and name > 1 %}` is false even when `name` is a string.
- ✅ **Numbers keep their precision.** Equality treats `10` and `10.0` as equal, and ordering compares integers without converting them to floating point.
- ✅ **Clear errors for unsupported uses.** Ordering a string against a number reports `RenderError::InvalidComparison` with both types, and a comparison used as text or as a loop iterable reports `RenderError::ExpressionNotSupported`. Both render a help line in `Template::diagnostic`.
- **Tests:** `tests/expressions.rs` covers every operator, mixed integer and float equality, ordering, boolean and null literals, string ordering, `and`/`or`/`not`, precedence, parentheses, filters in a comparison, short circuit, a comparison inside a loop, and both error variants.

### Added: Filters

- ✅ **Filters transform a value before it is inserted.** `{{name | upper}}` changes a placeholder, `{{nickname | default: "friend"}}` supplies a fallback, `{{tags | join: ", "}}` formats an array, and chains such as `{{name | trim | upper}}` apply left to right.
- ✅ **Six built in filters:** `upper`, `lower`, `trim`, `default: "text"`, `len` and `join: ", "`. `default` replaces a missing or null value, so a missing path becomes null before the filter runs.
- ✅ **Filters work in conditions and iterables.** `{% if items | len %}` tests the filtered value, and `{% for item in items | reverse %}` iterates over the filtered value, including a custom filter that returns an array.
- ✅ **Custom filters are registered on `TemplateOptions`.** `TemplateOptions::default().filter("shout", closure)` accepts a closure over the current value and the optional argument, and `FilterRegistry` exposes `insert`, `get`, `contains`, `remove`, `len` and `is_empty`.
- ✅ **Typed filter errors.** `RenderError::UnknownFilter` names an unregistered filter, and `RenderError::FilterFailed` carries the reason from a filter. Both include the DOCX part and render a help line in `Template::diagnostic`.
- **Tests:** `tests/filters.rs` covers each built in filter, chains, default with a missing path and with null, len and join, filters in a condition, filters in a loop body, a custom filter on an iterable, custom filter registration, both error variants, the missing value policy when no filter is present, and filters in a header.

### Added: Multi part templates

- ✅ **Headers, footers, footnotes and endnotes are templated when enabled.** `TemplateOptions::headers_and_footers(true)` renders `word/header*.xml` and `word/footer*.xml`, and `TemplateOptions::footnotes(true)` renders `word/footnotes.xml` and `word/endnotes.xml`. Both are off by default, so existing templates render exactly as before and every other part is copied through unchanged.
- ✅ **An enabled part takes the whole syntax.** Variable replacement, conditionals, paragraph loops, table row loops and split placeholders work in a header, footer, footnote or endnote exactly as they do in the body.
- ✅ **A disabled part is never parsed.** Its bytes are copied verbatim, so a placeholder looking sequence in a part that is switched off cannot fail the load or the render.
- ✅ **Errors name the part they came from.** A missing value or a bad placement in `word/header1.xml` reports that part, and `Template::diagnostic` points at the paragraph inside it.
- **Tests:** `tests/multi_part.rs` covers the default passthrough, each option on its own, both together, a loop in a header, a missing value with the part name, a broken part that is disabled, a broken part that is enabled, and a diagnostic inside a header.

### Added: Ergonomic public API

- ✅ **`docx_templating::render` loads a template and renders it in one call.** `render("template.docx", &invoice)?` wraps `Template::from_path` and `Template::render` for a template rendered once. Load with `Template::from_path` when the same template is rendered several times, because loading is the expensive step.
- ✅ **`Template::render` accepts more than a JSON value.** It takes `impl IntoContext`, implemented for `Context`, `serde_json::Value` and `&T where T: Serialize`, so `template.render(&invoice)` works without building a `Value` first. `Context` also implements `IntoContext`, `Serialize` and `Default`, which gives an empty object.
- ✅ **`Template` has a default type parameter.** `Template` on its own names the file backed template, and `Template<InMemoryPackageSource>` still names the in memory one.
- ✅ **`Template::from_bytes` accepts `impl Into<Vec<u8>>`**, so a byte slice or a byte array loads without the caller building a `Vec`.
- ✅ **`RenderedDocument` implements `AsRef<[u8]>` and `From<RenderedDocument> for Vec<u8>`**, so it can be handed to anything that takes bytes.
- ✅ **`Error::is_missing_value`** tells a missing field apart from a malformed template, which pairs with `MissingValuePolicy::Error`.
- ✅ `Template::with_options` and the `TemplateOptions` builders are `#[must_use]`.
- ✅ **`Diagnostic` shows errors like a compiler.** `diagnose(bytes, &error)` places a caret under the paragraph that failed when loading failed, and `Template::diagnostic(&error)` does the same for render errors with a help line naming the next step. Line numbers count paragraphs, so the snippet matches what a person sees in the document. `Diagnostic` exposes `message`, `part`, `line`, `column` and `help` for callers that log structured fields.
- ✅ **`Template::render_to_writer` writes the package to any `Write + Seek` destination**, so a caller can render straight into a file or socket. `Template::render` now delegates to it and keeps the in memory `RenderedDocument` for callers that want bytes.
- ✅ **`Template` is `Send` and `Sync`.** A loaded template is immutable, so one `Arc<Template>` can render on several threads at once. `tests/thread_safety.rs` pins the bounds for `Template`, `Context`, `RenderedDocument`, `TemplateOptions` and `Error`, and renders one shared template on four threads.
- **Tests:** `tests/public_api.rs` pins each shape, and the crate docs show both a JSON context and a borrowed struct.

### Docs — Reconcile with the current pipeline

- ✅ `SPECIFICATION.md` now describes the pure domain, the adapters and the public API, the current error enum (`Placement`, `Plan`, `Render`), and the current data flow. References to the removed `TextPlane`, `XmlRewriter`, `render/`, `xml/` and `engine/` are gone.
- ✅ `README.md` replaces the old phase history with how a render works today, and lists the module tree as it exists.
- ✅ `tests/architecture.rs` asserts the internal modules that actually exist (`domain`, `adapters`, `api`, `syntax`) instead of three deleted ones.

### Changed — Document model pipeline

- ✅ **One pipeline replaces the legacy renderer.** `Template::from_source` calls `parse_part` to build a lossless document tree, `bind` to attach the template syntax, `evaluate` to produce a resolved plan tree, `apply` to mutate a copy of the tree, and `serialize` to write the part. `src/xml/text_plane.rs`, `src/xml/paragraph_splitter.rs`, `src/xml/rewriter.rs`, `src/render/*` and the legacy `src/engine/*` are deleted.
- ✅ **Untouched content round trips byte identically.** Table properties, the grid, cell widths, header rows, hyperlinks, content controls, drawings and entity spelling survive. A row loop keeps the layout Word wrote for every generated row.
- ✅ **Each loop iteration carries its own local plan**, so nested loops and edits after a loop no longer shift coordinates. `@index`, `@first` and `@last` are available inside a loop, and `{{.}}` refers to the current item.
- ✅ **Unsupported placements fail at load with a typed error.** An inline loop, a tag that shares its container, a loop that wraps a table and a template hidden in an opaque element all return `Error::Placement(BindingError)` with the part and the offending element.
- ✅ **Evaluation and plan failures are typed.** Missing values, type mismatches and invalid plan targets surface as `Error::Render(RenderError)`; plan construction failures surface as `Error::Plan(PlanError)`.
- ✅ **A line break in a value emits `<w:br w:type="textWrapping"/>`**, and split paragraphs clone their paragraph properties and the run properties of the run that contains the break.
- ✅ **Bookmark ids are remapped when a range is cloned**, so generated rows do not share ids.
- ✅ **Rendering scales with the number of edits, not its square.** `Plan::new` used to compare every pair of edits to reject overlapping ones, rebuilding both extents for each comparison. A 5,000 placeholder document spent about 13 seconds there. Edits are now bucketed by the container or text node they touch, so the same document renders in about 0.2 seconds.
- **Tests:** `tests/real_fixtures.rs` adds eight fixtures exported from Microsoft Word. `tests/stress.rs` renders 50 nested loops, renders 5,000 templated blocks and round trips 5,000 plain blocks. `tests/architecture.rs` enforces the domain and adapter import rules and the module visibility rule.

### Breaking — Module visibility

- ✅ `docx_templating::engine`, `docx_templating::render`, `docx_templating::xml` and `docx_templating::syntax` are no longer public. `TextPlane`, `extract_text_plane`, `parse_template` and the legacy render plan types are gone.
- ✅ `pub mod docx`, `pub mod error` and `pub mod package` remain public. `BindingError`, `PlanError`, `RenderError`, `XmlError` and `ContextError` are re-exported at the crate root, and `XmlError` now lives in `error`.
- ✅ `Context::resolve` is crate visible only, because template paths are an internal representation. Callers outside the crate reach values by rendering a template.
- **Tests:** 223 lib tests, 160 integration tests and 15 doc tests pass.

### Fixed — Table layout preservation and render-order bugs

- ✅ **Empty table cells are repaired after rendering** — new `src/render/repair.rs` (`repair_document_structure`) runs at the end of `render_part` and inserts an empty `<w:p/>` into any `<w:tc>` left with no block-level child. A conditional that removes a cell's only paragraph used to emit `<w:tc></w:tc>`, which Word "repairs" on open by rewriting the table — the reported symptom was lost column widths and borders. Self-closing `<w:tc/>` is expanded the same way, and an empty `<w:body>` receives a paragraph. The pass returns the input bytes untouched when nothing needs repairing, so documents without template syntax are never re-serialized
- ✅ **Operations after a loop now target the right place** — `render_part` was reordered to run element removals → block removals → text replacements → loop expansions (previously loop expansions ran first, leaving every subsequent offset/index stale):
  - a `{{variable}}` placed after a paragraph loop, row loop or second loop was silently left unsubstituted
  - a paragraph-level `{% if %}` after a loop removed the wrong paragraphs (hiding its own tag text and deleting the following paragraph)
  - block removals computed on the original plane were applied to a plane extracted after paragraph/row removals
- ✅ **Loop expansion index tracking measures real deltas** — `apply_loop_expansions` / `apply_table_row_loop_expansions` now count the paragraphs/rows actually inserted instead of assuming `iterations × body_len`. The same-row case overlaps tag and body indices, so the old arithmetic double-counted and shifted every later expansion
- ✅ **Loop body validation uses document coordinates** — the eager per-iteration validation in `evaluate_for_node` evaluated fragment-relative AST spans against the document `TextPlane`, which mis-resolved nested blocks (and produced bogus placement errors)
- ✅ **Unsupported loop placements fail loudly** — a `{% for %}` / `{% endfor %}` tag that shares its paragraph (or table row) with other text used to render with the template syntax left in the output, or with the body duplicated next to a leftover tag. `ensure_tags_removable` now rejects such templates with an actionable `UnsupportedBlockPlacement` error instead. A loop whose body is not made of rows, and a loop that wraps a whole table from outside it, are rejected too
- ✅ **`tests/table_layout.rs`** — new regression suite: table properties/grid/cell widths/`tblHeader` survive rendering, emptied cells stay valid, row loops keep layout on every generated row, empty loops leave a valid table, and operations following a loop target the right text
- **Tests:** 442 passing, 0 failed (286 lib + 156 integration/fixture/property)

## [0.8.0] - Phase 10 Complete - 2026-08-14

### Phase 10 Hardening — Raw-Copy Optimization (Complete)

- ✅ **`PackageSource::raw_archive_bytes() -> Option<&[u8]>`** default method added to the trait (`src/package/source.rs`) — returns `None` by default; `ZipPackageSource` overrides to return `Some(&self.data)`
- ✅ **`ZipPackageWriter::copy_part` fast path**: when `raw_archive_bytes()` is `Some`, the entry is transferred verbatim via `ZipWriter::raw_copy_file` — no decompression or recompression cycle
- ✅ Silent fallback to decompress + recompress when raw copy fails — correctness is never traded for speed; `InMemoryPackageSource` and all other `PackageSource` implementors are unaffected
- ✅ `PackageWriter` trait, `Template`, and all call sites unchanged — optimization is transparent
- **Tests:** `raw_copy_produces_identical_content` (bit-for-bit equality), `finish_produces_valid_zip` restored; total **278 lib tests passing**

### Phase 10 Hardening — Property-Based Fuzz Coverage (Complete)

- ✅ **`tests/property_tests.rs`** — new integration test file using `proptest` v1.4
- ✅ **Parser group** (T006): `parser_never_panics` — arbitrary printable strings with `{{`/`}}`/`{%`/`%}` noise never cause `parse_template` to unwind; `plain_text_always_parses` — strings with no delimiter chars always return `Ok`
- ✅ **XML text-plane group** (T007): `text_plane_valid_xml_succeeds` — valid Word XML always parses; `text_plane_never_panics` — arbitrary bytes (0–1 KB) never cause `extract_text_plane` to unwind
- ✅ **ZIP + path group** (T008): `zip_loader_never_panics` — arbitrary bytes (0–4 KB) never cause `ZipPackageSource::from_bytes` to unwind; `path_resolver_never_panics` — arbitrary JSON + dot-separated path strings never cause context construction or path parsing to unwind
- **Tests:** 6 proptest cases, each running 100+ inputs; total suite **284 passing** (278 lib + 6 proptest)

### Phase 10 Hardening — Decompression Limit Guard (Complete)

- ✅ **`PackageError::EntrySizeExceeded { name, size, limit }`** replaces the former `EntryTooLarge(String)` in `src/package/mod.rs` — new struct variant carries the entry name, its declared uncompressed size, and the active limit for actionable error messages
- ✅ **`MAX_ENTRY_BYTES: u64 = 100 × 1024 × 1024`** (100 MiB) public constant in `src/package/zip_source.rs` — rejects any ZIP entry whose declared uncompressed size exceeds this threshold before decompression begins, preventing decompression-bomb attacks
- ✅ **`ZipPackageSource::read_part_with_limit(name, limit)`** private helper extracted from `read_part` — the limit check (`entry.size() > limit`) fires before `read_to_end`; `read_part` calls it with `MAX_ENTRY_BYTES`; tests inject a small limit (5 bytes) to exercise the error path without allocating 100 MiB
- **Tests:** 2 new unit tests (`read_part_within_size_limit_succeeds`, `read_part_exceeding_limit_returns_error`); total **275 lib tests passing**

### Phase 10 Hardening — Panic-Free Library Code (Partial)

- ✅ **`XmlError::NodeNotFound { node_id: usize }`** added to `src/xml/mod.rs` — new variant for the case where a replacement references a text node ID not present in the text plane (internal consistency guard)
- ✅ **`src/render/inline.rs`** — sole non-test `.unwrap()` in library code replaced with `.ok_or(XmlError::NodeNotFound { node_id })?`; library code is now fully `unwrap()`-free
- ✅ **`src/syntax/parser.rs`** — two panic risks eliminated:
  - `digit1.map(|s| s.parse().unwrap())` → `dec_uint.map(PathSegment::Index)`: `dec_uint` is the idiomatic winnow combinator for decimal unsigned integers; overflow now fails the parse cleanly instead of panicking
  - `input.chars().nth(1).unwrap()` → `input.chars().nth(1).map_or(false, |c| c.is_alphanumeric() || c == '_')`: also fixes a latent bug where a path segment starting with `_` after `.` (e.g. `._field`) would have been misidentified as the current-item `.` accessor
  - Removed unused `digit1` import; added `dec_uint` from `winnow::ascii`

### `preserve_whitespace` Option (Complete)

- ✅ `pub preserve_whitespace: bool` field added to `TemplateOptions` (default `true`)
- ✅ `TemplateOptions::preserve_whitespace(bool)` builder method
- ✅ When `true` (default): `xml:space="preserve"` is emitted on `<w:t>` elements whose replacement text has leading or trailing whitespace, preventing Word from stripping those spaces
- ✅ When `false`: the attribute is never emitted on replacement nodes; Word applies its own whitespace-normalisation rules
- ✅ Flag threaded through the full render pipeline:
  - `apply_replacements()` / `emit_word_break_sequence()` in `xml/rewriter.rs`
  - `emit_paragraph()` / `split_paragraph_at_newlines()` in `xml/paragraph_splitter.rs`
  - `apply_text_replacements()` in `render/inline.rs`, `render/block.rs`, `render/loop_renderer.rs`, `render/part_renderer.rs`
- ✅ Existing auto-detect behaviour is unchanged by default (`true` preserves all prior behaviour)
- ✅ `write_to_writer` on `RenderedDocument` now has a rustdoc comment (fixes `missing_docs` clippy warning)
- **Tests:** 5 new unit tests (3 in `options.rs`, 2 in `paragraph_splitter.rs`); total **409 passing, 0 failed**

### LineBreakPolicy — Newline Handling in Variable Values (Complete)

- ✅ `LineBreakPolicy` enum added to `src/options.rs` with two variants:
  - `InsertWordBreak` (default) — splits a multi-line value within the same `<w:p>` by emitting `<w:br w:type="textWrapping"/>` between segments
  - `SplitParagraph` — replaces the containing `<w:p>` with N separate paragraphs, each inheriting the original `<w:pPr>` and `<w:rPr>`
- ✅ `TemplateOptions::line_break_policy()` builder method; `Default` is `InsertWordBreak`
- ✅ `LineBreakPolicy` publicly re-exported from `lib.rs`
- ✅ `\r\n` normalised to `\n` before splitting in both policies
- ✅ All replacement text remains XML-escaped; escaping contract unchanged across both policies
- ✅ **`InsertWordBreak` implementation** in `src/xml/rewriter.rs`:
  - `apply_replacements` / `rewrite_with_replacements` gain a `LineBreakPolicy` parameter
  - Multi-line values suppress the original `<w:t>` start tag; `emit_word_break_sequence` emits interleaved `<w:t>…</w:t><w:br/>…<w:t>` groups in a single XML pass
  - `xml:space="preserve"` set per-segment when the segment has leading or trailing whitespace
- ✅ **`SplitParagraph` implementation** — new `src/xml/paragraph_splitter.rs`:
  - `split_paragraph_at_newlines(xml, node_id, replacement, part)` — single-pass scan locates the `<w:p>` containing the target `<w:t>` (by document-sequential node counter), captures raw `<w:pPr>` and `<w:rPr>` bytes, then reconstructs N `<w:p>` elements via `emit_paragraph`
  - `para_depth` decremented on every End event (not just `</w:p>`) — fix for depth tracker that previously never reached zero
  - `<w:t>` nodes in paragraphs preceding the target paragraph are counted during `Scanning` phase to keep the node counter document-sequential
- ✅ **`SplitParagraph` dispatch** in `src/render/inline.rs`:
  - `apply_text_replacements` gains `LineBreakPolicy` parameter
  - `partition_multiline_nodes` separates multi-line node texts: writes first segment to the rewrite map (keeps XML well-formed during the rewriter pass), pushes full escaped value to `split_nodes`
  - Post-rewrite pass calls `split_paragraph_at_newlines` for each split node in descending node-ID order so earlier paragraphs are not disturbed by later splits
- ✅ **`LineBreakPolicy` threaded through render pipeline**:
  - `src/render/part_renderer.rs` — passes `options.line_break_policy` to `apply_text_replacements`
  - `src/render/loop_renderer.rs` — both `apply_one_expansion` and `apply_one_row_expansion` pass `options.line_break_policy`; `block.rs` call site uses `LineBreakPolicy::InsertWordBreak` (block tag removal never produces user values with newlines)
- ✅ **Bug fix — `SplitParagraph` inside loops produced wrong output for iterations 2+**:
  - `apply_one_expansion` computed `added = iterations.len() × body_para_indices.len()` when calculating which template paragraphs to remove after insertion; `SplitParagraph` produces more paragraphs per iteration than the body template, so the remove step used the wrong offset and deleted rendered output instead of template paragraphs
  - Fix: added `count_paragraphs(xml)` helper that counts actual `<w:p` start tags in `rendered_copies`; `apply_one_expansion` now uses the real inserted count; `apply_loop_expansions` index-offset update uses before/after paragraph delta
- **Tests — 30 new unit tests:**
  - `options.rs` (5): default policy, builder methods, composability
  - `rewriter.rs` (10): single/multi node replace, escaping, whitespace preservation, document-sequential node IDs, `InsertWordBreak` two/three lines, CRLF normalisation, no-newline unchanged path
  - `paragraph_splitter.rs` (9): two/three-line split, CRLF, `<w:pPr>` inheritance, `<w:rPr>` inheritance, surrounding paragraphs preserved, empty segment, unknown node error, single-segment passthrough
  - `inline.rs` (6): simple replacement, `InsertWordBreak` with/without newline, CRLF, `SplitParagraph` two/three lines, no-newline stays single, surrounding paragraphs preserved
- **Tests — 35 new integration tests** in `tests/line_break_policy.rs`:
  - Default policy is `InsertWordBreak`
  - `InsertWordBreak`: two/three lines, CRLF, no newline, empty mid-segment, value-only newlines, adjacent literal text, XML escaping per segment, multiple variables in paragraph, truthy/falsy conditional, loop body
  - `SplitParagraph`: two/three lines, CRLF, no newline, empty segment produces empty paragraph, surrounding paragraphs preserved, multiple variables (only multiline splits), XML escaping, truthy/falsy conditional, loop body
  - Policy-independent: identical output for single-line values, `MissingValuePolicy::Empty` with both policies, trailing/leading newline edge cases, numeric/boolean value smoke tests, regression — existing replacement unaffected, XML escaping unaffected by policy
- **Total tests: 404 passing, 0 failed, 0 ignored** (268 lib + 41 fixture + 44 integration + 35 line-break integration + 16 doc)

### Phase 10 Hardening — Fix 3 Ignored Fixture Tests (Complete)

- ✅ **Bug A — double-escaping of `&` in multi-variable renders** (`fixture_inline_special_characters_are_escaped`)
  - `rewriter.rs` called `escape_text()` a second time on values that `inline.rs` had already escaped, producing `&amp;amp;` instead of `&amp;`
  - `rewriter.rs` reset `node_counter` to 0 at each `<w:p>` boundary; `inline.rs` keyed its replacement map by sequential fragment index across the whole document — both paragraphs' first `<w:t>` got the same key so the second variable was never applied
  - Fix: removed the second `escape_text()` call from `rewriter.rs` (callers pre-escape); removed the per-paragraph counter reset so the counter is monotonic document-wide; updated `TextPlane::nodes_in_range()` to return fragment indices (via `enumerate`) instead of paragraph-scoped `node_id` so both sides of the pipeline use the same key space
- ✅ **Bug B — inner paragraph loop silently dropped inside outer row loop** (`fixture_table_nested_cell_loop_renders_inner_items`)
  - `apply_one_row_expansion` (and `apply_one_expansion`) processed `text_replacements`, `block_removals`, and `para_removals` from each iteration plan but never called `apply_loop_expansions` on `iter_plan.loop_expansions()`
  - The inner `{% for item in order.items %}` paragraph loop produced a `LoopExpansion` in the plan that was silently dropped every iteration
  - Fix: inserted `apply_loop_expansions` call on any `nested_loop_expansions` from the iter plan, ordered after block/para removals and before text replacements in both `apply_one_expansion` and `apply_one_row_expansion`
- ✅ **Bug C — panic instead of error on structurally invalid for-block placement** (`table_invalid_placement_across_table_boundary_returns_error`)
  - `remove_paragraph_blocks` called `String::replace_range` with document-relative offsets against the shorter row-fragment text, causing a `range end index 48 out of range for slice of length 23` panic
  - Fix: added a bounds guard before `replace_range` — returns `Err(RenderError::UnsupportedBlockPlacement)` when `end > text.len()` or `start > end`
- All three `#[ignore]` attributes removed from `tests/fixture_tests.rs`
- **Tests:** full suite now **346 passing, 0 failed, 0 ignored** (245 lib + 41 fixture + 44 integration + 16 doc)

### Test Fixture Hardening — Phases 1–8 (Complete)

- ✅ `src/bin/gen_fixtures.rs` — reproducible fixture generator binary (`cargo run --bin gen-fixtures`) that writes all required `.docx`, `.xml`, and `.json` files to `tests/fixtures/`
- ✅ `tests/common/mod.rs` extended with `load_xml_fixture`, `load_fixture_json`, and `extract_part_xml` helpers
- ✅ **Phase 1 fixtures:** `package/valid-minimal.docx`, `package/missing-document.docx`, `package/missing-content-types.docx`
  - Tests: valid package loads and lists all parts; `validate_package` passes; missing `word/document.xml` fails validation with correct message; missing `[Content_Types].xml` fails validation; corrupt ZIP returns error; round-trip write + reload preserves all parts
- ✅ **Phase 2 XML fixtures:** `xml/simple-text.xml`, `xml/split-placeholder.xml`, `xml/whitespace.xml`, `xml/entities.xml`, `xml/nested-table.xml`
  - Tests: adjacent runs concatenated in TextPlane; split placeholder stitched into `{{name}}`; leading/trailing whitespace preserved; XML entities decoded to logical characters; table cell text captured in plane
- ✅ **Phase 5 inline fixtures:** `inline/simple.docx`, `inline/split-run.docx`, `inline/special-characters.docx`, `inline/missing-value.docx`, `inline/nested-path.docx` + matching `.json` context files
  - Tests: basic `{{name}}` replacement; split-run placeholder resolution; `MissingValuePolicy::Empty` removes placeholder; `MissingValuePolicy::KeepPlaceholder` preserves tag; default `Error` policy returns `Err`; nested path `{{user.address.city}}` resolves
- ✅ **Phase 6 conditional fixtures:** `conditional/simple-if.docx`, `conditional/if-else.docx`, `conditional/nested-if.docx` + 7 `.json` context files (true/false variants)
  - Tests: truthy `{% if %}` keeps content; falsy removes it; `{% else %}` branch switching; nested outer-true/inner-false; outer-false removes everything inside
- ✅ **Phase 7 loop fixtures:** `loop/simple-paragraph.docx`, `loop/empty-array.docx`, `loop/primitive-array.docx`, `loop/object-array.docx`, `loop/non-iterable.docx` + `.json` files
  - Tests: object array produces one paragraph per item in order; `<w:rPr>` bold property survives loop duplication; empty array removes loop paragraphs, surrounding text survives; `{{.}}` resolves for primitive arrays; multiple fields per item; non-array value returns `Err`
- ✅ **Phase 8 table fixtures:** `table/simple-row-loop.docx`, `table/empty-loop.docx`, `table/nested-cell-loop.docx`, `table/conditional-row.docx` + `.json` files
  - Tests: multi-column row loop with header row preserved; `<w:tbl>` and `<w:tblPr>` survive rendering; cell count consistent per row; empty loop removes template rows, keeps header and table; **RowRemoval path via `{% if %}` spanning full `<w:tr>`** — truthy keeps conditional row, falsy removes it, table survives both; table structure valid in both conditional outcomes
- ✅ **3 tests previously marked `#[ignore]`** — all three root causes resolved in Phase 10 hardening (see above); all tests now pass
  - `fixture_inline_special_characters_are_escaped` — inline offset-shift bug when `&` in value changes text length between replacements
  - `fixture_table_nested_cell_loop_renders_inner_items` — engine did not chain inner paragraph-loop scope through outer row-loop scope
  - `table_invalid_placement_across_table_boundary_returns_error` — `remove_paragraph_blocks` panicked instead of returning `Err` on invalid row-fragment offsets
- **Tests:** 38 fixture tests passing, 3 ignored; full suite **343 passing, 0 failed** (245 lib + 38 fixture + 44 integration + 16 doc)

### Phase 8 — Table-Row Loops and Nested Blocks (Complete)

- ✅ `{% for item in items %}...{% endfor %}` loop markers inside `<w:tr>` elements duplicate the entire row once per array element
- ✅ **Multi-row range**: `{% for %}` in its own tag row, one or more body rows, `{% endfor %}` in its own tag row — body rows cloned N times, tag rows removed
- ✅ **Same-row case**: all of `{% for %}`, body content, and `{% endfor %}` inside a single `<w:tr>` — whole row cloned, tag text stripped from each copy via inline block removal
- ✅ Empty array: all template rows removed cleanly, table structure preserved
- ✅ Missing/null iterable: treated as empty (no error, rows removed)
- ✅ Non-array iterable: returns `RenderError::ExpectedIterable`
- ✅ Multiple variables per body row (multiple cells, multiple `<w:t>` nodes)
- ✅ Surrounding rows (header/footer rows) preserved in correct order
- ✅ Conditional block (`{% if %}`) aligned with complete `<w:tr>` elements emits `RowRemoval` — row removed when false, no empty row left behind
- ✅ Nested `{% if %}` inside loop body cell: inline conditional works correctly per iteration copy
- ✅ Nested paragraph loop inside table cell: falls through to existing paragraph-loop pipeline
- ✅ `RowBoundary` struct added to `TextPlane` — records `(index, text_start, text_end)` for each `<w:tr>` in document order
- ✅ `TextPlane::rows_in_range(start, end)` — returns indices of fully-covered rows; mirrors `paragraphs_in_range` at row level
- ✅ `extract_text_plane_impl` updated to track `<w:tr>` open/close with a row counter alongside the existing paragraph counter
- ✅ `RenderOperation::TableRowLoopExpansion(TableRowLoopExpansion)` variant — sibling to `LoopExpansion`; stores `tag_row_indices`, `body_row_indices`, `iterations`, and `inline_tag_removals`
- ✅ `RenderOperation::RowRemoval { indices }` variant — sibling to `ParagraphRemoval`; whole-row deletion for conditional rows
- ✅ `TableRowLoopExpansion` / `inline_tag_removals` — fragment-relative spans of tag text to strip from each cloned row copy (same-row case)
- ✅ `resolve_loop_row_indices` in `evaluator.rs` — detects same-row vs. multi-row range; same-row detected via `rows_in_range(span.start, span.end)` returning exactly one row
- ✅ `evaluate_for_node` checks row context first (emits `TableRowLoopExpansion`) then falls through to paragraph path (`LoopExpansion`)
- ✅ `emit_removal` checks `rows_in_range` before `paragraphs_in_range`; emits `RowRemoval` when block aligns with complete rows
- ✅ `extract_rows_xml(xml, indices)` in `render/block.rs` — streaming extraction of `<w:tr>` bytes as a reusable fragment
- ✅ `remove_rows(xml, indices)` in `render/block.rs` — streaming suppression of `<w:tr>` elements by index
- ✅ `insert_rows(xml, before_index, new_xml)` in `render/block.rs` — splices rendered row copies before the template rows
- ✅ `apply_table_row_loop_expansions` / `apply_one_row_expansion` in `render/loop_renderer.rs` — per-iteration row fragment rendering with `EvalScope`, inline tag stripping, then insert + remove
- ✅ `render_part` Step 0 runs paragraph loop expansion then row loop expansion; Step 1 calls `remove_rows` before `remove_paragraphs`; offset adjustment accounts for row text removed
- ✅ All Phase 5–7 regression tests remain green
- **Tests:** 16 new unit tests (9 `block::row_tests` + 3 `loop_renderer::row_expansion_tests` + 2 `plan` + 2 `text_plane`) + 15 integration tests (14 table-row loop cases + 1 same-row case); total **245 lib + 44 integration + 16 doc = 305 passing**

### Phase 7 — Paragraph Loops (Complete)

- ✅ `{% for item in items %}...{% endfor %}` iteration over paragraph-level blocks
- ✅ Body paragraphs duplicated once per array element; tag paragraphs removed entirely
- ✅ Object arrays: `{{item.field}}` resolves against each element's scope
- ✅ Primitive arrays: `{{.}}` (current item) resolves to the primitive value
- ✅ Empty array: all loop paragraphs removed, no error, no empty lines
- ✅ Missing/null iterable: treated as empty (same behaviour as empty array)
- ✅ Non-array iterable: returns `RenderError::ExpectedIterable` with path and actual type
- ✅ Multiple variables in same body paragraph: `{{item.name}} x{{item.qty}}`
- ✅ Surrounding paragraphs preserved in correct order (header → items → footer)
- ✅ Multiple loop expansions in one document (sequential, correct index adjustment)
- ✅ `EvalScope` — per-iteration scope struct that checks the loop item name before the outer context; `PathSegment::Current` resolves to the loop item directly
- ✅ `evaluate_to_plan_with_scope` — internal variant that accepts an `EvalScope` for use by the loop renderer
- ✅ `shift_ast_spans(ast, delta)` — normalises body AST spans to fragment-relative offsets so substitution works against the extracted body fragment
- ✅ `RenderOperation::LoopExpansion(LoopExpansion)` variant added alongside `ParagraphRemoval` and `BlockRemoval`
- ✅ `LoopExpansion` / `LoopIteration` types in `engine/plan.rs`
- ✅ `extract_paragraphs_xml(xml, indices)` in `render/block.rs` — streaming extraction of target `<w:p>` bytes as a reusable fragment
- ✅ `insert_paragraphs(xml, before_index, new_xml)` in `render/block.rs` — splices rendered copies before the template paragraphs
- ✅ `apply_loop_expansions` in `render/loop_renderer.rs` — per-iteration direct fragment rendering with `EvalScope`, then insert + remove
- ✅ `render_part` gains Step 0: loop expansion before existing steps 1–4; signature gains `&TemplateOptions`
- ✅ **Bug fix in `inline.rs`:** `apply_text_replacements` now collects all per-node edits first and applies them in reverse-offset order against the original node text, preventing index-out-of-bounds when two replacements target the same `<w:t>` element
- **Tests:** 18 new unit tests (5 evaluator + 5 block + 5 loop_renderer + 1 plan + 2 inline) + 10 integration tests; **inline.rs regression** caught and fixed by this test expansion; total **229 lib + 31 integration + 16 doc = 276 passing**

- ✅ `{% if %}...{% endif %}` blocks spanning multiple `<w:p>` elements now work correctly
- ✅ Tag-only paragraphs (`{% if user.active %}`, `{% endif %}`) are removed entirely — no empty lines left behind
- ✅ Body paragraphs are kept (truthy) or removed (falsy) as whole XML elements, not just text erasure
- ✅ Variables inside surviving body paragraphs are substituted correctly after paragraph removal
- ✅ `{% else %}` branches work at paragraph level (same mechanics)
- ✅ Nested multi-paragraph conditionals work (outer and inner block combinations)
- ✅ Single-paragraph (inline) conditionals from Phase 6 are unaffected — full regression coverage
- ✅ `ParagraphBoundary` struct added to `TextPlane` — records `(index, text_start, text_end)` for each `<w:p>`
- ✅ `TextPlane::paragraphs_in_range(start, end)` — returns indices of fully-covered paragraphs
- ✅ `RenderOperation::ParagraphRemoval { indices }` variant added alongside `BlockRemoval`
- ✅ `RenderPlan::add_paragraph_removal()` and `paragraph_removals()` accessors added
- ✅ `evaluate_to_plan` gains `text_plane: &TextPlane` parameter; `emit_removal()` routes each removal to `ParagraphRemoval` or `BlockRemoval` based on paragraph boundary coverage
- ✅ `remove_paragraphs(xml, indices)` in `render/block.rs` — streaming XML pass that deletes `<w:p>` elements by index with nested-paragraph depth tracking
- ✅ `render_part` orchestration updated: paragraph removal → block removal → offset adjustment → variable substitution
- ✅ Offset adjustment now accounts for text removed by both paragraph deletions and block removals before recalculating variable positions
- **Tests:** 21 new tests (8 `text_plane` boundary/range unit tests + 4 `plan` unit tests + 5 `block::remove_paragraphs` unit tests + 1 `part_renderer` unit test + 8 integration tests); total **208 lib + 21 integration + 16 doc = 245 passing**

## [0.0.1] - Phase 6 Complete - 2026-08-14

### Phase 6 - Conditionals (Complete)

- ✅ Conditional block evaluation: `{% if condition %}...{% endif %}`
- ✅ Else branch support: `{% if condition %}...{% else %}...{% endif %}`
- ✅ Nested conditionals: conditionals inside other conditionals
- ✅ Variables inside conditionals: `{% if show_name %}{{name}}{% endif %}`
- ✅ `not` expression in conditions: `{% if not active %}`
- ✅ Truthiness evaluation (BR-020/BR-021): falsy values are `null`, `false`, `0`, `""`, `[]`, `{}`
- ✅ Template syntax removal: only the taken branch content appears in output
- ✅ `Node::span()` helper method added to AST for offset calculations
- ✅ `RenderOperation` enum: unified `TextReplacement` and `BlockRemoval` operations
- ✅ Render layer restructure: `inline.rs`, `block.rs`, `part_renderer.rs` modules
- ✅ `remove_paragraph_blocks()`: applies block removals via reverse-order text manipulation
- ✅ `adjust_replacement_offsets()`: recalculates variable offsets after block removals (delta tracking)
- ✅ Offset adjustment strategy: handles interaction between block removals and variable substitutions
- **Tests:** 14 new tests (7 evaluator + 3 block + 2 part_renderer + 5 integration - 1 multi-block commented); total **195 lib + 13 integration + 16 doc = 224 passing**
- **Technical debt documented:** Double text-plane extraction pattern noted for Phase 7+ optimization

### Added

- Initial project structure and engineering baseline
- Module skeleton for all layers (package, docx, xml, syntax, engine, render)
- Error type hierarchy with thiserror (inner detail propagated through display)
- Core dependencies: zip, quick-xml, serde, serde_json, winnow
- Test infrastructure with fixture system
- Documentation: README, SPECIFICATION, CHANGELOG

### Phase 5 - Inline Variable Replacement MVP (Complete)

- ✅ `Template<S: PackageSource>` struct with parse-once-at-load-time design
- ✅ `Template::from_path()`, `from_reader()`, `from_bytes()` constructors
- ✅ `Template::with_options()` builder method for configuring rendering behavior
- ✅ `Template::render(context)` → `RenderedDocument` (complete in-memory DOCX)
- ✅ `RenderedDocument` with `write_to_file()`, `as_bytes()`, `into_bytes()`
- ✅ `TemplateOptions` with `MissingValuePolicy` (Error / Empty / KeepPlaceholder)
- ✅ `RenderPlan` and `TextReplacement` offset-based intermediate representation
- ✅ `evaluate_to_plan()` — AST evaluation against Context producing RenderPlan
- ✅ `apply_plan_to_xml()` — maps offsets to XML nodes via TextPlane, applies replacements
- ✅ All user text XML-escaped automatically via existing Phase 2 infrastructure
- ✅ Split-placeholder support inherited from Phase 2 TextPlane
- ✅ Parser span tracking fixed: switched from `input.len()` (backwards) to `LocatingSlice` + `current_token_start()` (correct forward offsets)
- ✅ Snapshot tests updated to reflect corrected spans (12 snapshots regenerated)
- **Tests:** 24 new tests (7 template + 8 evaluator + 5 plan + 4 rendered/options); total 181 lib + 8 integration + 16 doc = **205 passing**

### Phase 2 - XML Text Normalization (Complete)

- ✅ `names.rs` — `W_NAMESPACE` constant and `is_w_element()` namespace-aware helper
- ✅ `escape.rs` — `escape_text()` and `escape_attribute()` wrappers over `quick_xml::escape`
- ✅ `text_plane.rs` — `TextPlane`, `TextFragment`, `XmlNodeId` types with `extract_text_plane()`
- ✅ `rewriter.rs` — `apply_replacements()` two-pass event-replay rewriter
- ✅ `normalize.rs` — whitespace normalization stub (Phase 6+ implementation target)
- ✅ Split placeholder reconstruction: `{{user.` + `name}}` across multiple `<w:t>` nodes
- ✅ Entity reference decoding: `Event::GeneralRef` handling for `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`
- ✅ XML escaping enforced on all user-supplied replacement text
- ✅ `xml:space="preserve"` set automatically when replacement has leading/trailing whitespace
- ✅ Malformed XML detection via unclosed `<w:t>` at EOF
- ✅ Paragraph-scoped node IDs reset at each `<w:p>` boundary
- **Tests:** 35 new unit tests across 5 modules; total 97 lib + 8 integration + 7 doc = 112 passing

### Phase 3 - Template Syntax Parser (Complete)

- ✅ AST types: `Node` (Text, Variable, If, For, Comment), `Expression` (Path, Not), `Path`, `PathSegment`
- ✅ `Span` type for source location tracking with Display implementation
- ✅ Single-pass winnow 1.0.4 parser (no separate lexer)
- ✅ Variable parsing: `{{name}}`, `{{user.name}}`, `{{items.0}}`, `{{.}}` (current item)
- ✅ Path expressions with field and index segments
- ✅ `not` expression support: `{{not active}}`
- ✅ Conditional blocks: `{% if condition %}...{% endif %}` with optional `{% else %}`
- ✅ Loop blocks: `{% for item in items %}...{% endfor %}`
- ✅ Comment nodes: `{# comment text #}`
- ✅ Nested block support (loops inside conditionals, etc.)
- ✅ Syntax error reporting with spans
- ✅ Snapshot testing with `insta` for AST verification (12 snapshots)
- ✅ Parser completely DOCX-independent (plain string input/output)
- **Tests:** 23 parser tests (11 unit + 12 snapshot); total 129 lib + 8 integration + 9 doc = 146 passing

### Phase 4 - Context and Data Lookup (Complete)

- ✅ `Context` struct wrapping `serde_json::Value` with public API
- ✅ `from_json()` and `from_serialize()` constructors for flexible context creation
- ✅ Path resolution: `resolve()` method traversing `Path` through JSON structure
- ✅ Field access: `user.name` → `context["user"]["name"]`
- ✅ Array indexing: `items.0` → `context["items"][0]`
- ✅ Nested path support: `order.items.2.price`
- ✅ Type mismatch errors: field access on non-object, index on non-array
- ✅ Truthiness evaluation: `is_truthy()` function implementing BR-020/BR-021
- ✅ Falsy values: `null`, `false`, `0`, `""`, `[]`, `{}`
- ✅ Value-to-string conversion: `value_to_string()` for document insertion
- ✅ String/number/boolean formatting, null/array/object rejection
- ✅ Current item (`.`) deferred to Phase 5 (requires loop scope context)
- **Tests:** 33 new tests (8 path + 12 truthiness + 7 conversion + 6 context integration); total 162 lib + 8 integration + 11 doc = 181 passing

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
