//! Post-render structural repair for DOCX XML.
//!
//! Word does not merely tolerate an invalid table structure — it silently
//! *rewrites* the document when it opens it, which users experience as "the
//! table layout is not preserved" (column widths reset, borders lost, rows
//! merged). The rule that template output breaks most easily is:
//!
//! > Every `<w:tc>` must contain at least one block-level child
//! > (`<w:p>`, `<w:tbl>` or `<w:sdt>`).
//!
//! A conditional that removes every paragraph of a cell leaves
//! `<w:tc></w:tc>`, which is invalid. This module restores the invariant by
//! inserting an empty `<w:p/>` into such a cell.
//!
//! The pass is a no-op for structurally valid input: when nothing needs
//! repairing the original bytes are returned unchanged, so documents without
//! template syntax are never re-serialized.

use crate::xml::names::is_w_element;
use crate::xml::XmlError;
use crate::Result;
use quick_xml::events::Event;
use quick_xml::{Reader, Writer};

/// Empty paragraph inserted into a table cell that would otherwise have no
/// block-level child.
const EMPTY_PARAGRAPH: &[u8] = b"<w:p/>";

/// An open `<w:tc>` whose end tag needs inspection before it is emitted.
struct CellFrame {
    /// Buffer holding everything written since the `<w:tc>` start tag.
    writer: Writer<Vec<u8>>,
    /// Whether a block-level child (`<w:p>`, `<w:tbl>`, `<w:sdt>`) was seen.
    has_block: bool,
}

/// Repair table structure so Word does not have to.
///
/// Returns the input unchanged (byte for byte) when no repair was necessary.
///
/// # Errors
///
/// Returns [`XmlError::Malformed`] if the XML is not well-formed.
pub(crate) fn repair_document_structure(xml: &[u8]) -> Result<Vec<u8>> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;

    let mut main = Writer::new(Vec::<u8>::new());
    let mut cells: Vec<CellFrame> = Vec::new();
    let mut changed = false;

    // Body bookkeeping: used to guarantee `<w:body>` never ends up empty.
    let mut depth: usize = 0;
    let mut body_depth: Option<usize> = None;
    let mut body_has_content = false;

    let mut buf = Vec::new();

    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|source| XmlError::Malformed {
                part: "structural repair".to_string(),
                source,
            })?;

        match &event {
            Event::Start(e) => {
                let name = std::str::from_utf8(e.name().as_ref())
                    .unwrap_or("")
                    .to_string();
                depth += 1;

                if is_w_element(&name, "body") {
                    body_depth = Some(depth);
                    body_has_content = false;
                } else if let Some(body) = body_depth {
                    if depth == body + 1 {
                        body_has_content = true;
                    }
                }

                if is_w_element(&name, "tc") {
                    let mut writer = Writer::new(Vec::new());
                    writer.write_event(event.clone()).map_err(write_error)?;
                    cells.push(CellFrame {
                        writer,
                        has_block: false,
                    });
                } else {
                    if is_block_level(&name) {
                        mark_cell_has_block(&mut cells);
                    }
                    write_event(&mut cells, &mut main, event.clone())?;
                }
            }
            Event::Empty(e) => {
                let name = std::str::from_utf8(e.name().as_ref())
                    .unwrap_or("")
                    .to_string();

                if let Some(body) = body_depth {
                    if depth == body {
                        body_has_content = true;
                    }
                }

                if is_w_element(&name, "tc") {
                    // `<w:tc/>` is an empty cell; give it the paragraph it needs.
                    write_empty_cell(&mut cells, &mut main, e)?;
                    changed = true;
                } else {
                    if is_block_level(&name) {
                        mark_cell_has_block(&mut cells);
                    }
                    write_event(&mut cells, &mut main, event.clone())?;
                }
            }
            Event::End(e) => {
                let name = std::str::from_utf8(e.name().as_ref())
                    .unwrap_or("")
                    .to_string();

                if is_w_element(&name, "tc") {
                    changed |= close_cell(&mut cells, &mut main, event.clone())?;
                } else {
                    if is_w_element(&name, "body") {
                        if !body_has_content {
                            // `<w:body></w:body>` is not a usable document.
                            sink(&mut cells, &mut main)
                                .get_mut()
                                .extend_from_slice(EMPTY_PARAGRAPH);
                            changed = true;
                        }
                        body_depth = None;
                    }
                    write_event(&mut cells, &mut main, event.clone())?;
                }

                depth = depth.saturating_sub(1);
            }
            Event::Eof => break,
            other => {
                write_event(&mut cells, &mut main, other.clone())?;
            }
        }

        buf.clear();
    }

    if !cells.is_empty() {
        // `read_event` reports EOF rather than an error for an unclosed tag, so
        // a truncated document would otherwise be silently shortened.
        return Err(XmlError::Malformed {
            part: "structural repair".to_string(),
            source: quick_xml::Error::IllFormed(quick_xml::errors::IllFormedError::MissingEndTag(
                "w:tc".to_string(),
            )),
        }
        .into());
    }

    if changed {
        Ok(main.into_inner())
    } else {
        Ok(xml.to_vec())
    }
}

/// Write `event` into the innermost open cell, or the main writer.
fn write_event(
    cells: &mut [CellFrame],
    main: &mut Writer<Vec<u8>>,
    event: Event<'_>,
) -> Result<()> {
    sink(cells, main).write_event(event).map_err(write_error)
}

/// Expand a self-closing `<w:tc/>` into a cell holding an empty paragraph.
fn write_empty_cell(
    cells: &mut [CellFrame],
    main: &mut Writer<Vec<u8>>,
    start: &quick_xml::events::BytesStart<'_>,
) -> Result<()> {
    let writer = sink(cells, main);
    writer
        .write_event(Event::Start(start.to_owned()))
        .map_err(write_error)?;
    writer.get_mut().extend_from_slice(EMPTY_PARAGRAPH);
    let end = quick_xml::events::BytesEnd::new(
        String::from_utf8_lossy(start.name().as_ref()).into_owned(),
    );
    writer.write_event(Event::End(end)).map_err(write_error)
}

/// The writer that receives the next event.
fn sink<'a>(cells: &'a mut [CellFrame], main: &'a mut Writer<Vec<u8>>) -> &'a mut Writer<Vec<u8>> {
    match cells.last_mut() {
        Some(cell) => &mut cell.writer,
        None => main,
    }
}

fn mark_cell_has_block(cells: &mut [CellFrame]) {
    if let Some(cell) = cells.last_mut() {
        cell.has_block = true;
    }
}

/// Close the innermost `<w:tc>`, inserting `<w:p/>` when it has no block child.
///
/// Returns `true` when the document was modified.
fn close_cell(
    cells: &mut Vec<CellFrame>,
    main: &mut Writer<Vec<u8>>,
    end: Event<'_>,
) -> Result<bool> {
    match cells.pop() {
        Some(mut cell) => {
            let repaired = !cell.has_block;
            if repaired {
                cell.writer.get_mut().extend_from_slice(EMPTY_PARAGRAPH);
            }
            cell.writer.write_event(end).map_err(write_error)?;
            sink(cells, main)
                .get_mut()
                .extend_from_slice(&cell.writer.into_inner());
            Ok(repaired)
        }
        None => {
            // Unbalanced markup: forward the end tag untouched.
            main.write_event(end).map_err(write_error)?;
            Ok(false)
        }
    }
}

/// Block-level elements that make a table cell non-empty.
fn is_block_level(name: &str) -> bool {
    is_w_element(name, "p") || is_w_element(name, "tbl") || is_w_element(name, "sdt")
}

fn write_error(source: std::io::Error) -> crate::Error {
    XmlError::Malformed {
        part: "structural repair".to_string(),
        source: source.into(),
    }
    .into()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn repair(xml: &str) -> String {
        String::from_utf8(repair_document_structure(xml.as_bytes()).unwrap()).unwrap()
    }

    #[test]
    fn valid_document_is_returned_unchanged() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        assert_eq!(repair(xml), xml);
    }

    #[test]
    fn empty_cell_gets_empty_paragraph() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let out = repair(xml);
        assert_eq!(
            out.matches("<w:tc><w:p/></w:tc>").count(),
            2,
            "both cells must hold a paragraph; got: {out}"
        );
    }

    #[test]
    fn cell_with_only_properties_gets_paragraph_after_properties() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:tcPr><w:tcW w:w="100" w:type="dxa"/></w:tcPr></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let out = repair(xml);
        let expected = r#"<w:tc><w:tcPr><w:tcW w:w="100" w:type="dxa"/></w:tcPr><w:p/></w:tc>"#;
        assert!(out.contains(expected), "got: {out}");
    }

    #[test]
    fn rowless_table_is_left_alone() {
        // A table without rows is schema-valid and intentionally preserved.
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/></w:tblPr><w:tblGrid><w:gridCol w:w="100"/></w:tblGrid></w:tbl></w:body></w:document>"#;
        assert_eq!(repair(xml), xml);
    }

    #[test]
    fn nested_table_counts_as_cell_content() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        assert_eq!(repair(xml), xml, "outer cell must not gain a paragraph");
    }

    #[test]
    fn empty_body_gets_paragraph() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body></w:body></w:document>"#;
        let out = repair(xml);
        assert!(out.contains("<w:body><w:p/></w:body>"), "got: {out}");
    }

    #[test]
    fn self_closing_cell_gets_empty_paragraph() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc/></w:tr></w:tbl></w:body></w:document>"#;
        let out = repair(xml);
        assert!(
            out.contains("<w:tc><w:p/></w:tc>"),
            "self-closing cell must be expanded: {out}"
        );
    }

    #[test]
    fn truncated_document_is_an_error() {
        // A cell left open at EOF must not silently drop the buffered content.
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:p/>"#;
        assert!(repair_document_structure(xml.as_bytes()).is_err());
    }

    #[test]
    fn nested_empty_cell_is_repaired() {
        let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:tbl><w:tr><w:tc><w:tbl><w:tr><w:tc></w:tc></w:tr></w:tbl></w:tc></w:tr></w:tbl></w:body></w:document>"#;
        let out = repair(xml);
        assert!(out.contains("<w:tc><w:p/></w:tc>"), "got: {out}");
    }
}
