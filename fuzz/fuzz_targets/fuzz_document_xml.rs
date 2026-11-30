#![no_main]

use docx_templating::Template;
use docx_templating::package::InMemoryPackageSource;
use libfuzzer_sys::fuzz_target;
use serde_json::json;

// Treat the input as `word/document.xml` and run the full pipeline on it.
//
// The package around the part is minimal, so every byte reaches the XML
// reader, the text projection, the template binder, the evaluator and the
// plan applier.
fuzz_target!(|data: &[u8]| {
    let mut source = InMemoryPackageSource::new();
    source.add_part(
        "[Content_Types].xml",
        br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
    );
    source.add_part(
        "_rels/.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
    );
    source.add_part("word/document.xml", data.to_vec());

    let template = match Template::from_source(source) {
        Ok(template) => template,
        Err(error) => {
            // Formatting a load error must never panic on a hostile span.
            let _ = docx_templating::diagnose(data, &error);
            return;
        }
    };

    let context = json!({
        "name": "Ada",
        "items": ["one", "two"],
        "rows": [{ "name": "a", "total": 1 }, { "name": "b", "total": 2 }],
        "user": { "name": "Ada", "active": true },
        "total": 3,
        "status": "open",
    });

    if let Err(error) = template.render(&context) {
        let _ = template.diagnostic(&error);
    }
});
