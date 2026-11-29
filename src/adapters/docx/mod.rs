//! WordprocessingML adapters.
//!
//! This module translates between raw part bytes and the domain document tree.
//! It is the only place in the new architecture that knows about `quick-xml`.

// The parser and writer are consumed by the pipeline in later tickets.
#![allow(dead_code)]

use crate::domain::document::{Document, Element, Node, Role, TextNode};
use quick_xml::events::Event;
use quick_xml::Reader;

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
                let value = text.decode().map_err(|error| ParseError::Malformed {
                    part: part.to_owned(),
                    message: error.to_string(),
                })?;
                let node = Node::Text(TextNode::original(raw.to_vec(), value.into_owned()));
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
    String::from_utf8_lossy(element.name().as_ref()).into_owned()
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
        "hyperlink" | "smartTag" | "fldSimple" => Role::InlineContainer,
        _ => Role::Opaque,
    }
}

/// Decode a general or character reference such as `amp` or `#65`.
fn decode_reference(content: &[u8]) -> String {
    let text = String::from_utf8_lossy(content);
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
    match text.as_ref() {
        "amp" => "&".to_owned(),
        "lt" => "<".to_owned(),
        "gt" => ">".to_owned(),
        "quot" => "\"".to_owned(),
        "apos" => "'".to_owned(),
        _ => format!("&{text};"),
    }
}

/// Decode the inner text of a CDATA section.
fn decode_cdata(content: &[u8]) -> String {
    let text = String::from_utf8_lossy(content);
    let trimmed = text
        .strip_prefix("<![CDATA[")
        .and_then(|rest| rest.strip_suffix("]]>"))
        .unwrap_or(&text);
    trimmed.to_owned()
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
    let head = String::from_utf8_lossy(&input[..head_len]);
    if let Some(decl) = head.find("encoding") {
        let rest = &head[decl + "encoding".len()..];
        if let Some(open) = rest.find(['"', '\'']) {
            let quote = rest.as_bytes()[open] as char;
            let tail = &rest[open + 1..];
            if let Some(close) = tail.find(quote) {
                let label = &tail[..close];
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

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
        assert_eq!(decode_reference(b"#65"), "A");
        assert_eq!(decode_reference(b"#x41"), "A");
        assert_eq!(decode_reference(b"amp"), "&");
        assert_eq!(decode_reference(b"unknown"), "&unknown;");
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
}
