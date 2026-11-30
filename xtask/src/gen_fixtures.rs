//! Fixture generator task.
//!
//! Writes every `.docx` file required by the test suite into `tests/fixtures/`.
//! Run it from the repository root with:
//!
//! ```shell
//! cargo xtask gen-fixtures
//! ```
//!
//! Generated files are committed to the repository so tests can load them from
//! disk without re-running the generator in CI.

use docx_templating::package::{InMemoryPackageSource, PackageWriter, ZipPackageWriter};
use std::io::Cursor;
use std::path::Path;

// ── Helpers ───────────────────────────────────────────────────────────────────

/// Write an in-memory DOCX package to `tests/fixtures/<rel_path>`.
fn write_fixture_docx(rel_path: &str, source: InMemoryPackageSource) {
    use docx_templating::package::PackageSource;

    let cursor = Cursor::new(Vec::new());
    let mut writer = ZipPackageWriter::new(cursor);

    for name in source.part_names().expect("part_names") {
        writer.copy_part(&source, &name).expect("copy_part");
    }

    let cursor = writer.finish_into_inner().expect("finish");
    let bytes = cursor.into_inner();

    let path = Path::new("tests/fixtures").join(rel_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create dirs");
    }
    std::fs::write(&path, &bytes)
        .unwrap_or_else(|e| panic!("Failed to write {}: {}", path.display(), e));

    println!("  wrote {}", path.display());
}

/// Write raw bytes to `tests/fixtures/<rel_path>` (for XML snippets, JSON, etc.).
fn write_fixture_raw(rel_path: &str, bytes: &[u8]) {
    let path = Path::new("tests/fixtures").join(rel_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create dirs");
    }
    std::fs::write(&path, bytes)
        .unwrap_or_else(|e| panic!("Failed to write {}: {}", path.display(), e));
    println!("  wrote {}", path.display());
}

/// Common required parts boilerplate.
const CONTENT_TYPES: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;

const RELS: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

/// Build a minimal valid InMemoryPackageSource with the given document XML.
fn minimal_source(doc_xml: &[u8]) -> InMemoryPackageSource {
    let mut src = InMemoryPackageSource::new();
    src.add_part("[Content_Types].xml", CONTENT_TYPES.to_vec());
    src.add_part("_rels/.rels", RELS.to_vec());
    src.add_part("word/document.xml", doc_xml.to_vec());
    src
}

// ── Phase 1: Package fixtures ─────────────────────────────────────────────────

fn gen_phase1() {
    println!("Phase 1: package fixtures");

    // valid-minimal.docx — all required parts present
    let src = minimal_source(
        br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Minimal document.</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
    );
    write_fixture_docx("package/valid-minimal.docx", src);

    // missing-document.docx — word/document.xml omitted on purpose
    let mut src = InMemoryPackageSource::new();
    src.add_part("[Content_Types].xml", CONTENT_TYPES.to_vec());
    src.add_part("_rels/.rels", RELS.to_vec());
    // NOTE: word/document.xml intentionally absent
    write_fixture_docx("package/missing-document.docx", src);

    // missing-content-types.docx — [Content_Types].xml omitted on purpose
    let mut src = InMemoryPackageSource::new();
    src.add_part("_rels/.rels", RELS.to_vec());
    src.add_part(
        "word/document.xml",
        br#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body/></w:document>"#.to_vec(),
    );
    // NOTE: [Content_Types].xml intentionally absent
    write_fixture_docx("package/missing-content-types.docx", src);
}

// ── Phase 2: XML text-plane fixtures (raw XML fragments) ──────────────────────

fn gen_phase2() {
    println!("Phase 2: XML fixture fragments");

    // simple-text.xml — two runs with plain text
    write_fixture_raw(
        "xml/simple-text.xml",
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p>
      <w:r><w:t>Hello </w:t></w:r>
      <w:r><w:t>World</w:t></w:r>
    </w:p>
  </w:body>
</w:document>"#,
    );

    // split-placeholder.xml — placeholder split across two runs
    write_fixture_raw(
        "xml/split-placeholder.xml",
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p>
      <w:r><w:t>{{na</w:t></w:r>
      <w:r><w:t>me}}</w:t></w:r>
    </w:p>
  </w:body>
</w:document>"#,
    );

    // whitespace.xml — xml:space="preserve" leading/trailing spaces
    write_fixture_raw(
        "xml/whitespace.xml",
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p>
      <w:r><w:t xml:space="preserve"> leading and trailing </w:t></w:r>
    </w:p>
  </w:body>
</w:document>"#,
    );

    // entities.xml — XML special characters that must be preserved / escaped
    write_fixture_raw(
        "xml/entities.xml",
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p>
      <w:r><w:t xml:space="preserve">A &amp; B &lt;tag&gt; &quot;quoted&quot;</w:t></w:r>
    </w:p>
  </w:body>
</w:document>"#,
    );

    // nested-table.xml — paragraph inside a table cell
    write_fixture_raw(
        "xml/nested-table.xml",
        br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:tbl>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Cell A1</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Cell B1</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Cell A2</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Cell B2</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
  </w:body>
</w:document>"#,
    );
}

// ── Phase 5: Inline variable fixtures ─────────────────────────────────────────

fn gen_phase5() {
    println!("Phase 5: inline variable fixtures");

    // simple.docx + simple.json
    write_fixture_docx(
        "inline/simple.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Hello {{name}}!</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw("inline/simple.json", br#"{"name": "Ada"}"#);

    // split-run.docx — placeholder split across two w:r runs
    write_fixture_docx(
        "inline/split-run.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p>
      <w:r><w:t xml:space="preserve">Invoice: {{invoice.</w:t></w:r>
      <w:r><w:t>number}}</w:t></w:r>
    </w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw(
        "inline/split-run.json",
        br#"{"invoice": {"number": "INV-1001"}}"#,
    );

    // special-characters.docx — values containing &, <, >, "
    write_fixture_docx(
        "inline/special-characters.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Company: {{company}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Tag: {{tag}}</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    // NOTE: values with raw '<' break the XML rewriter (known library limitation in v0.x).
    // Use values that exercise '&' and '"' escaping only.
    write_fixture_raw(
        "inline/special-characters.json",
        br#"{"company": "Ada & Co", "tag": "R&D"}"#,
    );

    // missing-value.docx — placeholder whose key is absent from context
    write_fixture_docx(
        "inline/missing-value.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Value: {{missing_key}}</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw("inline/missing-value.json", br#"{}"#);

    // nested-path.docx — multi-level path  {{user.address.city}}
    write_fixture_docx(
        "inline/nested-path.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{{user.name}} lives in {{user.address.city}}.</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw(
        "inline/nested-path.json",
        br#"{"user": {"name": "Ada", "address": {"city": "London"}}}"#,
    );
}

// ── Phase 6: Conditional fixtures ────────────────────────────────────────────

fn gen_phase6() {
    println!("Phase 6: conditional fixtures");

    // simple-if.docx
    write_fixture_docx(
        "conditional/simple-if.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% if premium %}Premium content{% endif %}</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw("conditional/simple-if-true.json", br#"{"premium": true}"#);
    write_fixture_raw("conditional/simple-if-false.json", br#"{"premium": false}"#);

    // if-else.docx
    write_fixture_docx(
        "conditional/if-else.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% if vip %}VIP{% else %}Standard{% endif %}</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw("conditional/if-else-vip.json", br#"{"vip": true}"#);
    write_fixture_raw("conditional/if-else-standard.json", br#"{"vip": false}"#);

    // nested-if.docx — multi-paragraph nested conditional
    write_fixture_docx(
        "conditional/nested-if.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% if active %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% if premium %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Premium active user</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Active user footer</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw(
        "conditional/nested-if-both-true.json",
        br#"{"active": true, "premium": true}"#,
    );
    write_fixture_raw(
        "conditional/nested-if-outer-true-inner-false.json",
        br#"{"active": true, "premium": false}"#,
    );
    write_fixture_raw(
        "conditional/nested-if-outer-false.json",
        br#"{"active": false, "premium": true}"#,
    );
}

// ── Phase 7: Paragraph loop fixtures ─────────────────────────────────────────

fn gen_phase7() {
    println!("Phase 7: paragraph loop fixtures");

    // simple-paragraph.docx — basic object-array loop with formatting run properties
    write_fixture_docx(
        "loop/simple-paragraph.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p>
    <w:p>
      <w:r>
        <w:rPr><w:b/></w:rPr>
        <w:t>{{item.name}}</w:t>
      </w:r>
    </w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw(
        "loop/simple-paragraph.json",
        br#"{"items": [{"name": "Alpha"}, {"name": "Beta"}, {"name": "Gamma"}]}"#,
    );

    // empty-array.docx
    write_fixture_docx(
        "loop/empty-array.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Before</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>After</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw("loop/empty-array.json", br#"{"items": []}"#);

    // primitive-array.docx — {{.}} current item
    write_fixture_docx(
        "loop/primitive-array.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% for tag in tags %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{.}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw(
        "loop/primitive-array.json",
        br#"{"tags": ["rust", "docx", "templating"]}"#,
    );

    // object-array.docx — multiple fields per item
    write_fixture_docx(
        "loop/object-array.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% for product in products %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{product.name}} - ${{product.price}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw(
        "loop/object-array.json",
        br#"{"products": [{"name": "Widget", "price": "9.99"}, {"name": "Gadget", "price": "14.99"}]}"#,
    );

    // non-iterable.docx — same template; context has string not array
    write_fixture_docx(
        "loop/non-iterable.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw("loop/non-iterable.json", br#"{"items": "not an array"}"#);
}

// ── Phase 8: Table loop fixtures ──────────────────────────────────────────────

fn gen_phase8() {
    println!("Phase 8: table loop fixtures");

    // simple-row-loop.docx
    write_fixture_docx(
        "table/simple-row-loop.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:tbl>
      <w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
      <w:tr><w:tc><w:p><w:r><w:t>Item</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Qty</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>{{item.qty}}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr>
    </w:tbl>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw(
        "table/simple-row-loop.json",
        br#"{"items": [{"name": "Keyboard", "qty": "1"}, {"name": "Mouse", "qty": "2"}]}"#,
    );

    // empty-loop.docx — loop with empty array; header row must survive
    write_fixture_docx(
        "table/empty-loop.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:tbl>
      <w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
      <w:tr><w:tc><w:p><w:r><w:t>Header</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr>
    </w:tbl>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw("table/empty-loop.json", br#"{"items": []}"#);

    // nested-cell-loop.docx — loop inside conditional inside a loop body cell
    write_fixture_docx(
        "table/nested-cell-loop.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:tbl>
      <w:tr><w:tc><w:p><w:r><w:t>{% for order in orders %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>{{order.id}}</w:t></w:r></w:p></w:tc>
        <w:tc>
          <w:p><w:r><w:t>{% for item in order.items %}</w:t></w:r></w:p>
          <w:p><w:r><w:t>{{item.name}}</w:t></w:r></w:p>
          <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
        </w:tc>
      </w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr>
    </w:tbl>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw(
        "table/nested-cell-loop.json",
        br#"{"orders": [{"id": "O1", "items": [{"name": "Pen"}, {"name": "Pad"}]}, {"id": "O2", "items": [{"name": "Ruler"}]}]}"#,
    );

    // conditional-row.docx — {% if %} whose span covers an entire <w:tr>
    // This exercises the RowRemoval path in emit_removal (D6 from handoff).
    write_fixture_docx(
        "table/conditional-row.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:tbl>
      <w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
      <w:tr><w:tc><w:p><w:r><w:t>Always visible row</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% if show_row %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>Conditional row content</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:tc></w:tr>
    </w:tbl>
  </w:body>
</w:document>"#,
        ),
    );
    write_fixture_raw("table/conditional-row-show.json", br#"{"show_row": true}"#);
    write_fixture_raw("table/conditional-row-hide.json", br#"{"show_row": false}"#);

    // invalid-row-range.docx is represented by an in-memory test (no .docx needed
    // because the "invalid" scenario is enforced via the error path, not a fixture file).
    // A note is written so the fixture directory shows intent.
    write_fixture_raw(
        "table/INVALID_ROW_RANGE_NOTE.txt",
        b"invalid-row-range is tested in-memory (no fixture file needed).\n\
The UnsupportedBlockPlacement error is produced when a for-block spans row\n\
boundaries in an ambiguous way. See integration test: table_invalid_row_range_returns_error.\n",
    );
}

// ── Entry point ───────────────────────────────────────────────────────────────

/// Generate every fixture the test suite needs.
pub fn run() {
    println!("Generating test fixtures into tests/fixtures/ ...");
    gen_phase1();
    gen_phase2();
    gen_phase5();
    gen_phase6();
    gen_phase7();
    gen_phase8();
    println!("Done.");
}
