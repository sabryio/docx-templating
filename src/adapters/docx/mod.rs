//! WordprocessingML adapters.
//!
//! This module translates between raw part bytes and the domain document tree.
//! It is the only place in the new architecture that knows about `quick-xml`.

// The parser and writer are consumed by the pipeline in later tickets.
#![allow(dead_code)]

use crate::domain::document::{Document, Element, Node, Role, TextNode};
use quick_xml::Reader;
use quick_xml::events::Event;

/// An error raised while reading a part.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ParseError {
    /// The part uses an encoding the pipeline does not support.
    #[error("unsupported encoding in {part}: {encoding}")]
    UnsupportedEncoding {
        /// The part name, for example `word/document.xml`.
        part: String,
        /// The detected encoding label.
        encoding: String,
    },

    /// The XML is not well formed.
    #[error("malformed XML in {part}: {message}")]
    Malformed {
        /// The part name.
        part: String,
        /// A short description of the problem.
        message: String,
    },

    /// The part has no root element.
    #[error("no root element in {part}")]
    NoRoot {
        /// The part name.
        part: String,
    },

    /// The part has more than one root element.
    #[error("multiple root elements in {part}")]
    MultipleRoots {
        /// The part name.
        part: String,
    },
}

impl ParseError {
    /// The part the error refers to.
    pub(crate) fn part(&self) -> &str {
        match self {
            ParseError::UnsupportedEncoding { part, .. }
            | ParseError::Malformed { part, .. }
            | ParseError::NoRoot { part }
            | ParseError::MultipleRoots { part } => part,
        }
    }
}

/// Parse a part into the domain document tree.
///
/// Every byte of the input is retained, either on the prolog, on the epilogue,
/// on an element's raw start and end tags, on a text node, or on a raw node.
pub(crate) fn parse_part(input: &[u8], part: &str) -> Result<Document, ParseError> {
    check_encoding(input, part)?;

    let mut reader = Reader::from_reader(input);
    reader.config_mut().trim_text(false);
    reader.config_mut().check_end_names = true;

    let mut buf = Vec::new();
    let mut builder = Builder::new(part);
    let mut last = 0usize;

    loop {
        let start = reader.buffer_position() as usize;
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|error| ParseError::Malformed {
                part: part.to_owned(),
                message: error.to_string(),
            })?;
        let end = reader.buffer_position() as usize;
        let raw = input.get(start..end).unwrap_or_default();

        match event {
            Event::Start(element) => {
                if builder.stack.is_empty() && builder.root.is_some() {
                    return Err(ParseError::MultipleRoots {
                        part: part.to_owned(),
                    });
                }
                let name = element_name(&element);
                let role = classify(&name);
                builder.stack.push(Element::new(
                    name,
                    role,
                    raw.to_vec(),
                    Vec::new(),
                    false,
                    Vec::new(),
                ));
            }
            Event::Empty(element) => {
                let name = element_name(&element);
                let role = classify(&name);
                let node = Element::self_closing(name, role, raw.to_vec());
                builder.attach_element(node)?;
            }
            Event::End(_) => {
                let mut element = builder.stack.pop().ok_or_else(|| ParseError::Malformed {
                    part: part.to_owned(),
                    message: "unexpected closing tag".to_owned(),
                })?;
                element.set_raw_end(raw.to_vec());
                builder.attach_element(element)?;
            }
            Event::Text(text) => {
                // quick-xml 0.42: BytesText derefs to &str; entity references
                // arrive as separate GeneralRef events, so this is plain text.
                let value: &str = text.as_ref();
                let node = Node::Text(TextNode::original(raw.to_vec(), value.to_owned()));
                builder.attach_content(node, raw)?;
            }
            Event::GeneralRef(reference) => {
                let value = decode_reference(reference.as_ref());
                let node = Node::Text(TextNode::original(raw.to_vec(), value));
                builder.attach_content(node, raw)?;
            }
            Event::CData(cdata) => {
                let value = decode_cdata(cdata.as_ref());
                let node = Node::Text(TextNode::original(raw.to_vec(), value));
                builder.attach_content(node, raw)?;
            }
            Event::Comment(_) | Event::PI(_) | Event::Decl(_) | Event::DocType(_) => {
                builder.attach_content(Node::Raw(raw.to_vec()), raw)?;
            }
            Event::Eof => break,
        }

        last = end;
    }

    if !builder.stack.is_empty() {
        return Err(ParseError::Malformed {
            part: part.to_owned(),
            message: format!("unclosed element, stopped at byte {last}"),
        });
    }

    let root = builder.root.ok_or_else(|| ParseError::NoRoot {
        part: part.to_owned(),
    })?;
    let prefix = detect_word_prefix(root.raw_start());

    Ok(Document::new(
        builder.prolog,
        root,
        builder.epilogue,
        prefix,
    ))
}

/// Incrementally builds the tree while events arrive.
struct Builder {
    stack: Vec<Element>,
    root: Option<Element>,
    prolog: Vec<u8>,
    epilogue: Vec<u8>,
    part: String,
}

impl Builder {
    fn new(part: &str) -> Self {
        Self {
            stack: Vec::new(),
            root: None,
            prolog: Vec::new(),
            epilogue: Vec::new(),
            part: part.to_owned(),
        }
    }

    fn attach_element(&mut self, element: Element) -> Result<(), ParseError> {
        if let Some(parent) = self.stack.last_mut() {
            parent.push_child(Node::Element(element));
        } else if self.root.is_none() {
            self.root = Some(element);
        } else {
            return Err(ParseError::MultipleRoots {
                part: self.part.clone(),
            });
        }
        Ok(())
    }

    fn attach_content(&mut self, node: Node, raw: &[u8]) -> Result<(), ParseError> {
        if let Some(parent) = self.stack.last_mut() {
            parent.push_child(node);
        } else if self.root.is_none() {
            self.prolog.extend_from_slice(raw);
        } else {
            self.epilogue.extend_from_slice(raw);
        }
        Ok(())
    }
}

fn element_name(element: &quick_xml::events::BytesStart<'_>) -> String {
    element.name().as_ref().to_string()
}

/// Assign a structural role from the qualified element name.
fn classify(name: &str) -> Role {
    let local = name.rsplit(':').next().unwrap_or(name);
    match local {
        "document" => Role::Document,
        "body" => Role::Body,
        "p" => Role::Paragraph,
        "r" => Role::Run,
        "t" => Role::Text,
        "tbl" => Role::Table,
        "tr" => Role::Row,
        "tc" => Role::Cell,
        "pPr" => Role::ParagraphProps,
        "rPr" => Role::RunProps,
        "tblPr" => Role::TableProps,
        "tblGrid" => Role::TableGrid,
        "trPr" => Role::RowProps,
        "tcPr" => Role::CellProps,
        "sectPr" => Role::SectionProps,
        "sdt" | "sdtContent" | "customXml" | "ins" => Role::BlockContainer,
        "hdr" | "ftr" | "footnotes" | "endnotes" | "footnote" | "endnote" => Role::BlockContainer,
        "hyperlink" | "smartTag" | "fldSimple" => Role::InlineContainer,
        _ => Role::Opaque,
    }
}

/// Decode a general or character reference such as `amp` or `#65`.
///
/// In quick-xml 0.42, `BytesRef` derefs to `&str`, so this takes `&str` directly.
fn decode_reference(text: &str) -> String {
    if let Some(hex) = text.strip_prefix("#x").or_else(|| text.strip_prefix("#X")) {
        return u32::from_str_radix(hex, 16)
            .ok()
            .and_then(char::from_u32)
            .map(|character| character.to_string())
            .unwrap_or_else(|| format!("&{text};"));
    }
    if let Some(decimal) = text.strip_prefix('#') {
        return decimal
            .parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map(|character| character.to_string())
            .unwrap_or_else(|| format!("&{text};"));
    }
    match text {
        "amp" => "&".to_owned(),
        "lt" => "<".to_owned(),
        "gt" => ">".to_owned(),
        "quot" => "\"".to_owned(),
        "apos" => "'".to_owned(),
        _ => format!("&{text};"),
    }
}

/// Decode the inner text of a CDATA section.
///
/// In quick-xml 0.42, the CDATA event content derefs to `&str`.
fn decode_cdata(content: &str) -> String {
    content
        .strip_prefix("<![CDATA[")
        .and_then(|rest| rest.strip_suffix("]]>"))
        .unwrap_or(content)
        .to_owned()
}

/// Find the prefix bound to the WordprocessingML namespace on the root element.
fn detect_word_prefix(raw_start: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw_start);
    let marker = "wordprocessingml/2006/main";
    if let Some(index) = text.find(marker) {
        let before = &text[..index];
        if let Some(xmlns) = before.rfind("xmlns:") {
            let rest = &before[xmlns + "xmlns:".len()..];
            if let Some(equal) = rest.find('=') {
                let prefix = rest[..equal].trim();
                if !prefix.is_empty() {
                    return prefix.to_owned();
                }
            }
        }
    }
    "w".to_owned()
}

/// Reject encodings the pipeline does not support.
fn check_encoding(input: &[u8], part: &str) -> Result<(), ParseError> {
    if input.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(ParseError::UnsupportedEncoding {
            part: part.to_owned(),
            encoding: "UTF-8 with byte order mark".to_owned(),
        });
    }
    if input.starts_with(&[0xFF, 0xFE]) || input.starts_with(&[0xFE, 0xFF]) {
        return Err(ParseError::UnsupportedEncoding {
            part: part.to_owned(),
            encoding: "UTF-16".to_owned(),
        });
    }

    let head_len = input.len().min(256);
    let head = String::from_utf8_lossy(input.get(..head_len).unwrap_or(input));
    if let Some(decl) = head.find("encoding") {
        let rest = head.get(decl + "encoding".len()..).unwrap_or("");
        if let Some(open) = rest.find(['"', '\'']) {
            let quote = rest.as_bytes().get(open).copied().unwrap_or(b'"') as char;
            let tail = rest.get(open + 1..).unwrap_or("");
            if let Some(close) = tail.find(quote) {
                let label = tail.get(..close).unwrap_or("");
                if !label.eq_ignore_ascii_case("utf-8") && !label.eq_ignore_ascii_case("utf8") {
                    return Err(ParseError::UnsupportedEncoding {
                        part: part.to_owned(),
                        encoding: label.to_owned(),
                    });
                }
            }
        }
    }

    Ok(())
}

/// Write a document back to bytes.
///
/// An untouched tree reproduces the input exactly. A dirty text node writes its
/// escaped value inside the original start tag.
pub(crate) fn serialize(document: &Document) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(document.prolog());
    write_element(document.root(), &mut out);
    out.extend_from_slice(document.epilogue());
    out
}

fn write_element(element: &Element, out: &mut Vec<u8>) {
    write_start_tag(element, out);
    if element.is_self_closing() {
        return;
    }
    for child in element.children() {
        match child {
            Node::Element(child) => write_element(child, out),
            Node::Text(text) => write_text(text, out),
            Node::Raw(bytes) => out.extend_from_slice(bytes),
        }
    }
    out.extend_from_slice(element.raw_end());
}

fn write_start_tag(element: &Element, out: &mut Vec<u8>) {
    let raw = element.raw_start();
    let needs_preserve = element.role() == Role::Text
        && element
            .children()
            .iter()
            .filter_map(Node::as_text)
            .any(|text| text.is_dirty() && text.preserve_space());

    if !needs_preserve || raw.windows(9).any(|window| window == b"xml:space") {
        out.extend_from_slice(raw);
        return;
    }

    match raw.iter().rposition(|byte| *byte == b'>') {
        Some(position) => {
            out.extend_from_slice(raw.get(..position).unwrap_or_default());
            out.extend_from_slice(b" xml:space=\"preserve\"");
            out.extend_from_slice(raw.get(position..).unwrap_or_default());
        }
        None => out.extend_from_slice(raw),
    }
}

fn write_text(text: &TextNode, out: &mut Vec<u8>) {
    if text.is_dirty() {
        escape_into(text.value(), out);
    } else {
        out.extend_from_slice(text.raw());
    }
}

fn escape_into(value: &str, out: &mut Vec<u8>) {
    for byte in value.bytes() {
        match byte {
            b'&' => out.extend_from_slice(b"&amp;"),
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            b'"' => out.extend_from_slice(b"&quot;"),
            b'\'' => out.extend_from_slice(b"&apos;"),
            other => out.push(other),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::*;
    use crate::domain::document::Role;

    const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

    fn parse(xml: &str) -> Document {
        parse_part(xml.as_bytes(), "word/document.xml").unwrap()
    }

    #[test]
    fn captures_declaration_and_whitespace() {
        let xml = format!(
            "{HEADER}\n<!-- note -->\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\n  <w:body/>\n</w:document>\n"
        );
        let document = parse(&xml);
        let prolog = String::from_utf8_lossy(document.prolog());
        assert!(prolog.contains("<?xml"));
        assert!(prolog.contains("<!-- note -->"));
        assert!(document.prolog().starts_with(HEADER.as_bytes()));
        assert_eq!(
            String::from_utf8_lossy(document.epilogue()),
            "\n",
            "trailing newline must land in the epilogue"
        );
    }

    #[test]
    fn assigns_roles() {
        let xml = format!(
            "{HEADER}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:tbl><w:tblPr/><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"
        );
        let document = parse(&xml);
        assert_eq!(document.root().role(), Role::Document);
        let body = document.body().unwrap();
        assert_eq!(body.role(), Role::Body);
        let table = body.blocks().next().unwrap();
        assert_eq!(table.role(), Role::Table);
        let row = table.rows().next().unwrap();
        assert_eq!(row.role(), Role::Row);
        let cell = row.cells().next().unwrap();
        assert_eq!(cell.role(), Role::Cell);
        let paragraph = cell.blocks().next().unwrap();
        assert_eq!(paragraph.role(), Role::Paragraph);
        let run = paragraph
            .children()
            .iter()
            .filter_map(Node::as_element)
            .find(|element| element.role() == Role::Run)
            .unwrap();
        let text = run
            .children()
            .iter()
            .filter_map(Node::as_element)
            .find(|element| element.role() == Role::Text)
            .unwrap();
        assert_eq!(text.text(), "x");
    }

    #[test]
    fn unknown_element_is_opaque_and_kept() {
        let xml = format!(
            "{HEADER}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:drawing><w:docPr id=\"1\"/></w:drawing></w:body></w:document>"
        );
        let document = parse(&xml);
        let drawing = document.body().unwrap().children()[0].as_element().unwrap();
        assert_eq!(drawing.role(), Role::Opaque);
        assert_eq!(drawing.children().len(), 1);
        assert_eq!(drawing.raw_start(), b"<w:drawing>");
        assert_eq!(drawing.raw_end(), b"</w:drawing>");
    }

    #[test]
    fn detects_word_prefix() {
        let xml = format!(
            "{HEADER}<x:document xmlns:x=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><x:body/></x:document>"
        );
        let document = parse(&xml);
        assert_eq!(document.word_prefix(), "x");
    }

    #[test]
    fn defaults_prefix_to_w() {
        let xml = format!("{HEADER}<document><body/></document>");
        let document = parse(&xml);
        assert_eq!(document.word_prefix(), "w");
    }

    #[test]
    fn rejects_byte_order_mark() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"<w:document/>");
        let error = parse_part(&bytes, "word/document.xml").unwrap_err();
        assert!(matches!(
            error,
            ParseError::UnsupportedEncoding { ref encoding, .. } if encoding.contains("byte order")
        ));
    }

    #[test]
    fn rejects_utf16_declaration() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"/>";
        let error = parse_part(xml.as_bytes(), "word/document.xml").unwrap_err();
        assert!(matches!(
            error,
            ParseError::UnsupportedEncoding { ref encoding, .. } if encoding == "UTF-16"
        ));
    }

    #[test]
    fn truncated_document_is_an_error() {
        let xml = format!(
            "{HEADER}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>"
        );
        let error = parse_part(xml.as_bytes(), "word/document.xml").unwrap_err();
        assert!(matches!(error, ParseError::Malformed { .. }));
    }

    #[test]
    fn entity_reference_is_preserved_and_decoded() {
        let xml = format!(
            "{HEADER}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p><w:r><w:t>a &amp; b</w:t></w:r></w:p></w:body></w:document>"
        );
        let document = parse(&xml);
        let paragraph = document.body().unwrap().blocks().next().unwrap();
        assert_eq!(paragraph.text(), "a & b");
        let text = paragraph.text_elements()[0];
        let raws: Vec<&[u8]> = text
            .children()
            .iter()
            .filter_map(Node::as_text)
            .map(|node| node.raw())
            .collect();
        assert!(raws.iter().any(|raw| *raw == b"&amp;"));
    }

    #[test]
    fn numeric_character_reference_is_decoded() {
        assert_eq!(decode_reference("#65"), "A");
        assert_eq!(decode_reference("#x41"), "A");
        assert_eq!(decode_reference("amp"), "&");
        assert_eq!(decode_reference("unknown"), "&unknown;");
    }

    #[test]
    fn self_closing_element_keeps_its_form() {
        let xml = format!(
            "{HEADER}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p/></w:body></w:document>"
        );
        let document = parse(&xml);
        let paragraph = document.body().unwrap().blocks().next().unwrap();
        assert!(paragraph.is_self_closing());
        assert_eq!(paragraph.raw_start(), b"<w:p/>");
        assert!(paragraph.raw_end().is_empty());
    }

    #[test]
    fn cdata_is_text_and_keeps_markers() {
        let xml = format!(
            "{HEADER}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p><w:r><w:t><![CDATA[a & b]]></w:t></w:r></w:p></w:body></w:document>"
        );
        let document = parse(&xml);
        let paragraph = document.body().unwrap().blocks().next().unwrap();
        assert_eq!(paragraph.text(), "a & b");
    }

    #[test]
    fn dirty_text_is_escaped() {
        let xml = format!(
            "{HEADER}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"
        );
        let mut document = parse(&xml);
        {
            let text = find_first_dirty_target(document.body_mut().unwrap());
            let node = text.children_mut()[0].as_text_mut().unwrap();
            node.set_value("a & b <c> \"d\" 'e'".to_owned());
        }
        let out = serialize(&document);
        let rendered = String::from_utf8(out).unwrap();
        assert!(rendered.contains("a &amp; b &lt;c&gt; &quot;d&quot; &apos;e&apos;"));
    }

    fn find_first_dirty_target(element: &mut Element) -> &mut Element {
        find_text(element).expect("a text node")
    }

    fn find_text(element: &mut Element) -> Option<&mut Element> {
        if element.role() == Role::Text {
            return Some(element);
        }
        for child in element.children_mut() {
            if let Node::Element(child) = child
                && let Some(found) = find_text(child)
            {
                return Some(found);
            }
        }
        None
    }

    #[test]
    fn preserve_space_is_added_for_edge_whitespace() {
        let xml = format!(
            "{HEADER}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"
        );
        let mut document = parse(&xml);
        let text = find_first_dirty_target(document.body_mut().unwrap());
        let node = text.children_mut()[0].as_text_mut().unwrap();
        node.set_value(" padded ".to_owned());
        node.set_preserve_space(true);
        let out = serialize(&document);
        let rendered = String::from_utf8(out).unwrap();
        assert!(rendered.contains("xml:space=\"preserve\""));
    }

    fn assert_bytes_equal(actual: &[u8], expected: &[u8], label: &str) {
        if actual == expected {
            return;
        }
        let index = actual
            .iter()
            .zip(expected)
            .position(|(left, right)| left != right)
            .unwrap_or_else(|| actual.len().min(expected.len()));
        let start = index.saturating_sub(40);
        let end = (index + 40).min(actual.len().min(expected.len()));
        panic!(
            "round trip differs for {label} at byte {index}\n expected: {:?}\n actual:   {:?}",
            String::from_utf8_lossy(&expected[start..end]),
            String::from_utf8_lossy(&actual[start..end]),
        );
    }

    fn collect_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(_) => return,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_files(&path, out);
            } else {
                out.push(path);
            }
        }
    }

    fn document_xml_from_docx(bytes: &[u8]) -> Option<Vec<u8>> {
        let cursor = std::io::Cursor::new(bytes);
        let mut archive = zip::ZipArchive::new(cursor).ok()?;
        let mut file = archive.by_name("word/document.xml").ok()?;
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut out).ok()?;
        Some(out)
    }

    #[test]
    fn every_fixture_part_round_trips() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut files = Vec::new();
        collect_files(&root, &mut files);

        let mut checked = 0;
        for file in files {
            match file.extension().and_then(|extension| extension.to_str()) {
                Some("docx") => {
                    let bytes = std::fs::read(&file).unwrap();
                    if let Some(xml) = document_xml_from_docx(&bytes) {
                        let document = parse_part(&xml, "word/document.xml")
                            .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
                        assert_bytes_equal(
                            &serialize(&document),
                            &xml,
                            &file.display().to_string(),
                        );
                        checked += 1;
                    }
                }
                Some("xml") => {
                    let xml = std::fs::read(&file).unwrap();
                    let document = parse_part(&xml, "part.xml")
                        .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
                    assert_bytes_equal(&serialize(&document), &xml, &file.display().to_string());
                    checked += 1;
                }
                _ => {}
            }
        }
        assert!(
            checked >= 10,
            "expected to check fixtures, checked {checked}"
        );
    }
}
