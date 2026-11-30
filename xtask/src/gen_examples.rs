//! Example template generator task.
//!
//! Writes every `.docx` template required by the `examples/` programs into
//! `examples/input/`. Run it once from the repository root before running any
//! example:
//!
//! ```shell
//! cargo xtask gen-examples
//! cargo run --example 01_hello_world
//! ```
//!
//! The generated files are committed to the repository so examples work from a
//! fresh clone without re-running the generator.

use docx_templating::package::{
    InMemoryPackageSource, PackageSource, PackageWriter, ZipPackageWriter,
};
use std::io::Cursor;
use std::path::Path;

// ── Boilerplate ───────────────────────────────────────────────────────────────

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

fn minimal_source(doc_xml: &[u8]) -> InMemoryPackageSource {
    let mut src = InMemoryPackageSource::new();
    src.add_part("[Content_Types].xml", CONTENT_TYPES.to_vec());
    src.add_part("_rels/.rels", RELS.to_vec());
    src.add_part("word/document.xml", doc_xml.to_vec());
    src
}

fn write_template(name: &str, source: InMemoryPackageSource) {
    let cursor = Cursor::new(Vec::new());
    let mut writer = ZipPackageWriter::new(cursor);
    for part in source.part_names().expect("part_names") {
        writer.copy_part(&source, &part).expect("copy_part");
    }
    let bytes = writer.finish_into_inner().expect("finish").into_inner();

    let path = Path::new("examples/input").join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create dirs");
    }
    std::fs::write(&path, &bytes)
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
    println!("  wrote {}", path.display());
}

// ── Templates ─────────────────────────────────────────────────────────────────

fn gen_hello_world() {
    write_template(
        "hello-world.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Hello, {{name}}! Welcome to docx-templating.</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
}

fn gen_invoice() {
    write_template(
        "invoice.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>INVOICE</w:t></w:r></w:p>
    <w:p><w:r><w:t>From: {{company}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Invoice #: {{invoice_number}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Date: {{date}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Bill To: {{client.name}}, {{client.address}}</w:t></w:r></w:p>
    <w:p><w:r><w:t> </w:t></w:r></w:p>
    <w:tbl>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Description</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Qty</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Unit Price</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% for item in items %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>{{item.description}}</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>{{item.qty}}</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>{{item.unit_price}}</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% if discount_applied %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>{{discount_label}}</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t> </w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>-{{discount_amount}}</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>TOTAL</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t> </w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>{{total}}</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
  </w:body>
</w:document>"#,
        ),
    );
}

fn gen_employee_contract() {
    write_template(
        "contract.docx",
        minimal_source(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>EMPLOYMENT AGREEMENT</w:t></w:r></w:p>
    <w:p><w:r><w:t> </w:t></w:r></w:p>
    <w:p><w:r><w:t>This agreement is entered into on {{start_date}} between the Company and {{employee_name}}.</w:t></w:r></w:p>
    <w:p><w:r><w:t>Role: {{role}} | Department: {{department}} | Annual Salary: {{salary}}</w:t></w:r></w:p>
    <w:p><w:r><w:t> </w:t></w:r></w:p>
    <w:p><w:r><w:t>{% if has_probation %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>PROBATION: Employment is subject to a {{probation_months}}-month probationary period.</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% if remote_allowed %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>REMOTE WORK: The employee is authorised to work remotely subject to manager approval.</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Signed: ___________________________     Date: ___________</w:t></w:r></w:p>
  </w:body>
</w:document>"#),
    );
}

fn gen_report() {
    write_template(
        "report.docx",
        minimal_source(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>MONTHLY OPERATIONS REPORT</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{company}} | {{month}}</w:t></w:r></w:p>
    <w:p><w:r><w:t> </w:t></w:r></w:p>
    <w:p><w:r><w:t>{% for dept in departments %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>--- {{dept.name}} (Head: {{dept.head}}, Headcount: {{dept.headcount}}) ---</w:t></w:r></w:p>
    <w:p><w:r><w:t>Highlights:</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% for highlight in dept.highlights %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>  - {{.}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p>
    <w:p><w:r><w:t> </w:t></w:r></w:p>
    <w:p><w:r><w:t>End of report.</w:t></w:r></w:p>
  </w:body>
</w:document>"#),
    );
}

fn gen_missing_value() {
    write_template(
        "missing-value.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Dear {{name}}, thank you for contacting {{company}}.</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
}

fn gen_line_break() {
    // Same template used for both InsertWordBreak and SplitParagraph examples.
    write_template(
        "line-break.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Ship To:</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{address}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Thank you for your order.</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
}

fn gen_certificate() {
    write_template(
        "certificate.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>CERTIFICATE OF COMPLETION</w:t></w:r></w:p>
    <w:p><w:r><w:t> </w:t></w:r></w:p>
    <w:p><w:r><w:t>This is to certify that</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{student_name}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>has successfully completed</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{course}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% if with_honours %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{{honours_text}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>{% endif %}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Date: {{date}}</w:t></w:r></w:p>
    <w:p><w:r><w:t> </w:t></w:r></w:p>
    <w:p><w:r><w:t>Director of Studies: ___________________________</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
}

fn gen_order_confirmation() {
    // Used by example 08 (bytes API).
    write_template(
        "order-confirmation.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Order Confirmation</w:t></w:r></w:p>
    <w:p><w:r><w:t>Customer: {{customer}}</w:t></w:r></w:p>
    <w:p><w:r><w:t>Order #{{order_id}} placed on {{date}}.</w:t></w:r></w:p>
    <w:p><w:r><w:t>Total: {{total}}</w:t></w:r></w:p>
  </w:body>
</w:document>"#,
        ),
    );
}

fn gen_catalogue() {
    write_template(
        "catalogue.docx",
        minimal_source(
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Product Catalogue - Export date: {{export_date}}</w:t></w:r></w:p>
    <w:tbl>
      <w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>SKU</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Product Name</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Price</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Stock</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% for p in products %}</w:t></w:r></w:p></w:tc></w:tr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>{{p.sku}}</w:t></w:r></w:tc>
        <w:tc><w:p><w:r><w:t>{{p.name}}</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>{{p.price}}</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>{{p.stock}}</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr><w:tc><w:p><w:r><w:t>{% endfor %}</w:t></w:r></w:p></w:tc></w:tr>
    </w:tbl>
  </w:body>
</w:document>"#,
        ),
    );
}

fn gen_renewal_letter() {
    // Used by example 10 (batch render).
    write_template(
        "renewal-letter.docx",
        minimal_source(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Dear {{name}},</w:t></w:r></w:p>
    <w:p><w:r><w:t> </w:t></w:r></w:p>
    <w:p><w:r><w:t>Your {{plan}} subscription (ref: {{ref_number}}) for {{company}} is due for renewal on {{renewal_date}}.</w:t></w:r></w:p>
    <w:p><w:r><w:t> </w:t></w:r></w:p>
    <w:p><w:r><w:t>Please contact us to confirm your renewal or discuss upgrade options.</w:t></w:r></w:p>
    <w:p><w:r><w:t> </w:t></w:r></w:p>
    <w:p><w:r><w:t>Kind regards,</w:t></w:r></w:p>
    <w:p><w:r><w:t>The docx-templating Team</w:t></w:r></w:p>
  </w:body>
</w:document>"#),
    );
}

// ── Entry point ───────────────────────────────────────────────────────────────

/// Generate every example template.
pub fn run() {
    println!("Generating example templates into examples/input/ ...");
    std::fs::create_dir_all("examples/input").expect("create examples/input");
    std::fs::create_dir_all("examples/output").expect("create examples/output");
    gen_hello_world();
    gen_invoice();
    gen_employee_contract();
    gen_report();
    gen_missing_value();
    gen_line_break();
    gen_certificate();
    gen_order_confirmation();
    gen_catalogue();
    gen_renewal_letter();
    println!("Done. Run any example with: cargo run --example <name>");
}
