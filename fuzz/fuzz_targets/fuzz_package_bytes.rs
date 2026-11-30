#![no_main]

use docx_templating::Template;
use libfuzzer_sys::fuzz_target;
use serde_json::json;

// Treat the input as a complete DOCX package.
//
// A package that loads is rendered, the output is loaded again, and the round
// trip is expected to stay a valid package.
fuzz_target!(|data: &[u8]| {
    let template = match Template::from_bytes(data.to_vec()) {
        Ok(template) => template,
        Err(error) => {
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

    match template.render(&context) {
        Ok(rendered) => {
            let output = rendered.as_bytes().to_vec();
            assert!(
                Template::from_bytes(output).is_ok(),
                "a rendered document must stay a loadable package"
            );
        }
        Err(error) => {
            let _ = template.diagnostic(&error);
        }
    }
});
