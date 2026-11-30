//! # Invoice Generation
//!
//! Generates a B2B invoice with a line-item table loop and a conditional
//! discount row.
//!
//! **First run:** `cargo run --bin gen-examples`
//! **Then:** `cargo run --example 02_invoice`

use docx_templating::Template;
use serde_json::json;
use std::path::Path;

fn main() {
    let template = Template::from_path("examples/input/invoice.docx")
        .expect("template not found — run `cargo run --bin gen-examples` first");

    let context = json!({
        "company": "Acme Corp",
        "invoice_number": "INV-2026-0042",
        "date": "2026-08-14",
        "client": {
            "name": "Globex Inc",
            "address": "742 Evergreen Terrace, Springfield IL"
        },
        "items": [
            { "description": "SaaS License (Annual)", "qty": "1", "unit_price": "$1,200.00" },
            { "description": "Premium Support",        "qty": "1", "unit_price": "$300.00"   }
        ],
        "discount_applied": true,
        "discount_label": "Loyalty Discount 10%",
        "discount_amount": "$150.00",
        "total": "$1,350.00"
    });

    let rendered = template.render(context).expect("render");

    let out_dir = Path::new("examples/output");
    let out_path = out_dir.join("invoice.docx");
    rendered.write_to_file(&out_path).expect("write");

    println!("Written: {}", out_path.display());
}
