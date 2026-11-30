//! # Employee Contract — Typed Context
//!
//! Demonstrates `Context::from_serialize` with a `#[derive(Serialize)]` struct.
//! Generates an employment contract with optional probation and remote-work clauses.
//!
//! **First run:** `cargo run --bin gen-examples`
//! **Then:** `cargo run --example 03_employee_contract`

use docx_templating::{Context, Template};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
struct EmployeeContract {
    employee_name: String,
    start_date: String,
    role: String,
    salary: String,
    department: String,
    has_probation: bool,
    probation_months: u32,
    remote_allowed: bool,
}

fn main() {
    let template = Template::from_path("examples/input/contract.docx")
        .expect("template not found — run `cargo run --bin gen-examples` first");

    let data = EmployeeContract {
        employee_name: "Grace Hopper".into(),
        start_date: "2026-09-01".into(),
        role: "Senior Engineer".into(),
        salary: "$180,000".into(),
        department: "Engineering".into(),
        has_probation: true,
        probation_months: 3,
        remote_allowed: true,
    };

    let ctx = Context::from_serialize(&data).expect("serialize context");
    let rendered = template.render(ctx).expect("render");

    let out_dir = Path::new("examples/output");
    let out_path = out_dir.join("contract.docx");
    rendered.write_to_file(&out_path).expect("write");

    println!("Written: {}", out_path.display());
}
