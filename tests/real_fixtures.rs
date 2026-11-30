//! Tests over fixtures exported from Microsoft Word.
//!
//! These files carry the markup Word actually writes: table properties, a grid,
//! cell and row properties, hyperlinks, content controls, drawings and
//! bookmarks. They prove the library preserves that markup instead of only
//! handling the minimal synthetic fixtures.

mod common;

use docx_templating::package::{PackageSource, ZipPackageSource};

/// Read one part from a fixture exactly as it is stored.
fn original_part(path: &str, part: &str) -> String {
    let bytes = common::load_fixture(path);
    let source = ZipPackageSource::from_bytes(bytes).expect("load fixture package");
    let data = source
        .read_part(part)
        .expect("read part")
        .expect("part is present");
    String::from_utf8(data).expect("part is UTF-8")
}

/// Read `word/document.xml` from a fixture exactly as it is stored.
fn original_document_xml(path: &str) -> String {
    original_part(path, "word/document.xml")
}

/// Render a fixture with the context stored next to it.
fn render(docx: &str, json: &str) -> docx_templating::RenderedDocument {
    let bytes = common::load_fixture(docx);
    let context = common::load_fixture_json(json);
    let template = docx_templating::Template::from_bytes(bytes).expect("load template");
    template.render(context).expect("render template")
}

/// Render a fixture and return its `word/document.xml`.
fn render_document_xml(docx: &str, json: &str) -> String {
    common::extract_document_xml(&render(docx, json))
}

/// Find the index just past the `>` that closes the tag starting at the front
/// of `xml`, skipping quoted attribute values.
fn tag_end(xml: &str) -> Option<usize> {
    let mut quote = None;
    for (index, ch) in xml.char_indices() {
        match quote {
            Some(expected) => {
                if ch == expected {
                    quote = None;
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                '>' => return Some(index + 1),
                _ => {}
            },
        }
    }
    None
}

/// Collect every element with the given name, including its start and end tag.
///
/// Both paired and self closing elements are returned. The scan only matches a
/// name boundary, so `w:tblPr` does not match `w:tblPrEx`.
fn elements(xml: &str, name: &str) -> Vec<String> {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let mut found = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find(&open) {
        let after_open = &rest[start + open.len()..];
        let is_boundary = after_open.starts_with('>')
            || after_open.starts_with('/')
            || after_open.starts_with(char::is_whitespace);
        if !is_boundary {
            rest = after_open;
            continue;
        }
        let candidate = &rest[start..];
        let Some(open_end) = tag_end(candidate) else {
            break;
        };
        if candidate[..open_end].ends_with("/>") {
            found.push(candidate[..open_end].to_string());
            rest = &candidate[open_end..];
            continue;
        }
        let Some(end) = candidate.find(&close) else {
            break;
        };
        found.push(candidate[..end + close.len()].to_string());
        rest = &candidate[end + close.len()..];
    }
    found
}

/// Collect the `w:id` of every bookmark start.
fn bookmark_ids(xml: &str) -> Vec<String> {
    xml.match_indices("<w:bookmarkStart")
        .filter_map(|(index, _)| {
            let rest = &xml[index..];
            let end = rest.find('>')?;
            let tag = &rest[..end];
            let id_start = tag.find("w:id=\"")? + "w:id=\"".len();
            let id_rest = &tag[id_start..];
            let id_end = id_rest.find('"')?;
            Some(id_rest[..id_end].to_string())
        })
        .collect()
}

// ── Table layout ─────────────────────────────────────────────────────────────

#[test]
fn real_table_row_loop_preserves_word_table_layout() {
    let template = original_document_xml("real/table-row-loop.docx");
    let xml = render_document_xml("real/table-row-loop.docx", "real/table-row-loop.json");

    // The header row and both generated rows must be present.
    assert!(xml.contains("Item"), "header text must survive");
    assert!(xml.contains("Keyboard"), "first item must appear");
    assert!(xml.contains("Mouse"), "second item must appear");
    assert!(!xml.contains("{%"), "no loop tags may remain");
    assert!(!xml.contains("{"), "no placeholders may remain");

    // Table properties and the grid are not cloned, so they must match byte
    // for byte.
    assert_eq!(
        elements(&template, "w:tblPr"),
        elements(&xml, "w:tblPr"),
        "table properties must be unchanged"
    );
    assert_eq!(
        elements(&template, "w:tblGrid"),
        elements(&xml, "w:tblGrid"),
        "the table grid must be unchanged"
    );
    assert_eq!(elements(&xml, "w:gridCol").len(), 2);

    // Every generated cell keeps a cell property block that Word wrote.
    let template_cells = elements(&template, "w:tcPr");
    let output_cells = elements(&xml, "w:tcPr");
    assert_eq!(
        output_cells.len(),
        6,
        "header plus two data rows, two cells each"
    );
    for cell in &output_cells {
        assert!(
            template_cells.contains(cell),
            "generated cell properties must come from the template: {cell}"
        );
    }

    // The header row is still marked as a repeating header.
    let header_rows = elements(&xml, "w:trPr")
        .into_iter()
        .filter(|properties| properties.contains("w:tblHeader"))
        .count();
    assert_eq!(header_rows, 1, "exactly one header row must remain");
    assert!(
        elements(&xml, "w:tblPr")
            .iter()
            .any(|properties| properties.contains("w:tblLayout")),
        "fixed table layout must survive"
    );
}

#[test]
fn real_table_without_tags_round_trips_byte_identically() {
    let original = original_document_xml("real/table-plain.docx");
    let rendered = render_document_xml("real/table-plain.docx", "real/table-plain.json");
    assert_eq!(
        rendered, original,
        "a table without template syntax must round trip byte identically"
    );
}

// ── Untouched inline content ─────────────────────────────────────────────────

#[test]
fn real_hyperlink_survives_untouched() {
    let original = original_document_xml("real/hyperlink.docx");
    let rendered = render("real/hyperlink.docx", "real/hyperlink.json");
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("<w:hyperlink"), "the hyperlink must survive");
    assert!(
        xml.contains("r:id=\"rId4\""),
        "the hyperlink relationship must survive: {xml}"
    );
    assert_eq!(
        xml, original,
        "a hyperlink document must round trip byte identically"
    );

    // The target itself lives in the relationships part, which must not change.
    let original_rels = original_part("real/hyperlink.docx", "word/_rels/document.xml.rels");
    let rendered_rels = common::extract_part_xml(&rendered, "word/_rels/document.xml.rels");
    assert!(
        original_rels.contains("https://example.com"),
        "the fixture must carry an external hyperlink target"
    );
    assert_eq!(
        rendered_rels, original_rels,
        "the relationships part must be copied untouched"
    );
}

#[test]
fn real_content_control_survives_untouched() {
    let original = original_document_xml("real/content-control.docx");
    let xml = render_document_xml("real/content-control.docx", "real/content-control.json");

    assert!(xml.contains("<w:sdt>"), "the content control must survive");
    assert!(
        xml.contains("Protected content"),
        "the content control text must survive"
    );
    assert_eq!(
        xml, original,
        "a content control document must round trip byte identically"
    );
}

#[test]
fn real_placeholder_inside_a_content_control_renders_in_place() {
    let template = original_document_xml("real/content-control-template.docx");
    let xml = render_document_xml(
        "real/content-control-template.docx",
        "real/content-control-template.json",
    );

    // A content control that wraps blocks is a typed container, so a
    // placeholder inside it is supported and keeps the control around it.
    assert!(xml.contains("<w:sdt>"), "the content control must survive");
    assert!(
        xml.contains("Hello Ada"),
        "the placeholder must be replaced"
    );
    assert!(!xml.contains("{{"), "no placeholders may remain");

    // The control properties are not part of the rendered text, so they must
    // come through untouched.
    assert_eq!(
        elements(&template, "w:sdtPr"),
        elements(&xml, "w:sdtPr"),
        "content control properties must be unchanged"
    );
}

#[test]
fn real_drawing_survives_untouched() {
    let original = original_document_xml("real/drawing.docx");
    let rendered = render("real/drawing.docx", "real/drawing.json");
    let xml = common::extract_document_xml(&rendered);

    assert!(xml.contains("<w:drawing>"), "the drawing must survive");
    assert_eq!(
        xml, original,
        "a drawing document must round trip byte identically"
    );

    // The image itself is a binary part that must be copied verbatim.
    let image = common::load_fixture("real/drawing.docx");
    let source = ZipPackageSource::from_bytes(image).expect("load fixture package");
    let original_image = source
        .read_part("word/media/image1.png")
        .expect("read image part")
        .expect("image part is present");
    assert_eq!(
        common::extract_part_bytes(&rendered, "word/media/image1.png"),
        original_image,
        "the embedded image must be copied untouched"
    );
}

// ── Bookmarks and split runs ─────────────────────────────────────────────────

#[test]
fn real_bookmark_in_a_cloned_row_gets_a_unique_id() {
    let xml = render_document_xml("real/bookmark-loop.docx", "real/bookmark-loop.json");

    assert!(xml.contains("Keyboard"), "first item must appear");
    assert!(xml.contains("Mouse"), "second item must appear");
    assert!(!xml.contains("{%"), "no loop tags may remain");

    let ids = bookmark_ids(&xml);
    assert_eq!(ids.len(), 2, "one bookmark per generated row: {ids:?}");
    assert_ne!(ids[0], ids[1], "cloned bookmarks must not share an id");
}

#[test]
fn real_split_run_placeholder_keeps_the_first_run_formatting() {
    let xml = render_document_xml(
        "real/split-run-formatting.docx",
        "real/split-run-formatting.json",
    );

    assert!(
        xml.contains("Hello"),
        "text before the placeholder must survive"
    );
    assert!(xml.contains(">Ada<"), "the value must survive");
    assert!(
        xml.contains(">!<"),
        "text after the placeholder must survive: {xml}"
    );
    assert!(!xml.contains("{{"), "no placeholders may remain");

    let value_start = xml.find(">Ada<").expect("replacement text") + 1;
    let run_start = xml[..value_start]
        .rfind("<w:r>")
        .expect("the replacement sits in a run");
    let run = &xml[run_start..value_start];
    assert!(
        run.contains("<w:b/>"),
        "the first covered run keeps its bold formatting: {run}"
    );
}
