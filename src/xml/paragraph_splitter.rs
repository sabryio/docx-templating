//! Paragraph splitting for multi-line variable replacements.
//!
//! When `LineBreakPolicy::SplitParagraph` is active and a resolved value
//! contains `\n`, the placeholder's containing `<w:p>` must be split into N
//! separate paragraphs — one per line segment — each inheriting the original
//! paragraph's `<w:pPr>` and the original run's `<w:rPr>`.
//!
//! ## Strategy
//!
//! A single-pass XML scan collects three things:
//!
//! 1. All bytes that precede the target `<w:p>` — emitted verbatim.
//! 2. The target paragraph's structure: `<w:pPr>` bytes, the run's `<w:rPr>`
//!    bytes, and the run's `<w:t>` node position.
//! 3. All bytes that follow the target `<w:p>` — emitted verbatim.
//!
//! The target paragraph is then replaced by N reconstructed paragraphs using
//! the collected structural pieces.

// The old pipeline is unused since T009 and is removed in T011.
#![allow(dead_code)]

use crate::xml::XmlError;
use crate::xml::names::is_w_element;
use quick_xml::events::Event;
use quick_xml::{Reader, Writer};

/// Split a paragraph at every `\n` in a replacement value.
///
/// Locates the `<w:p>` that contains `<w:t>` node `node_id` (0-based,
/// document-sequential) and replaces it with N `<w:p>` elements — one per
/// line in `replacement` (after `\r\n` normalisation). Each produced paragraph
/// carries the original `<w:pPr>` and a `<w:r>` with the original `<w:rPr>`.
///
/// Paragraphs for empty line segments (e.g. `"a\n\nb"`) produce a paragraph
/// with an empty `<w:t/>`.
///
/// # Errors
///
/// Returns [`XmlError::UnexpectedStructure`] if `node_id` is not found in
/// `xml`, or if the XML is malformed.
pub(crate) fn split_paragraph_at_newlines(
    xml: &[u8],
    node_id: usize,
    replacement: &str,
    preserve_whitespace: bool,
    part: &str,
) -> crate::Result<Vec<u8>> {
    // Normalise line endings once up-front.
    let normalised = replacement.replace("\r\n", "\n");
    let segments: Vec<&str> = normalised.split('\n').collect();

    let parsed = parse_target_paragraph(xml, node_id, part)?;

    let mut out: Vec<u8> = Vec::with_capacity(xml.len() + segments.len() * 256);

    // Bytes before the target paragraph.
    out.extend_from_slice(&parsed.before);

    // Emit one <w:p> per segment.
    for segment in &segments {
        emit_paragraph(
            &mut out,
            &parsed.p_pr_bytes,
            &parsed.r_pr_bytes,
            segment,
            preserve_whitespace,
        )?;
    }

    // Bytes after the target paragraph.
    out.extend_from_slice(&parsed.after);

    Ok(out)
}

// ── Internal data ─────────────────────────────────────────────────────────────

/// Everything extracted from the XML needed to reconstruct the split paragraphs.
struct ParsedParagraph {
    /// Raw XML bytes before the target `<w:p>` (exclusive).
    before: Vec<u8>,
    /// Raw bytes of the `<w:pPr>` element, if present (empty if absent).
    p_pr_bytes: Vec<u8>,
    /// Raw bytes of the `<w:rPr>` element inside the target run, if present.
    r_pr_bytes: Vec<u8>,
    /// Raw XML bytes after the closing `</w:p>` of the target paragraph.
    after: Vec<u8>,
}

// ── XML parsing ───────────────────────────────────────────────────────────────

/// Walk the XML and extract the three regions around the target paragraph.
fn parse_target_paragraph(
    xml: &[u8],
    target_node_id: usize,
    part: &str,
) -> crate::Result<ParsedParagraph> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);

    // Track byte positions so we can slice `xml` directly for the before/after
    // regions — avoids re-serialising events we haven't changed.
    let mut node_counter = 0usize;

    // State machine:
    //   Scanning  → looking for the paragraph that owns `target_node_id`
    //   InPara    → inside a candidate paragraph, counting t-nodes
    //   Done      → target paragraph fully consumed
    #[derive(PartialEq)]
    enum Phase {
        Scanning,
        InPara,
        Done,
    }

    let mut phase = Phase::Scanning;

    // Byte offset of the `<w:p>` start tag of the target paragraph.
    let mut para_start_offset: u64 = 0;
    // Byte offset just past the `</w:p>` end tag of the target paragraph.
    let mut para_end_offset: u64 = 0;

    // Within the target paragraph: raw bytes of pPr and rPr.
    let mut p_pr_bytes: Vec<u8> = Vec::new();
    let mut r_pr_bytes: Vec<u8> = Vec::new();

    // Nesting depth inside the target paragraph (for finding the matching </w:p>).
    let mut para_depth = 0usize;
    // Whether we're currently collecting pPr or rPr bytes.
    let mut collecting_p_pr = false;
    let mut collecting_r_pr = false;
    let mut p_pr_depth = 0usize;
    let mut r_pr_depth = 0usize;

    // Track how many <w:t> nodes we've seen before entering this paragraph, so
    // we know whether target_node_id lives in this paragraph.
    let mut nodes_before_para = 0usize;

    let mut buf = Vec::new();

    loop {
        let event_start = reader.buffer_position();

        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = e.name();
                let name_str = name.as_ref();

                match phase {
                    Phase::Scanning => {
                        if is_w_element(name_str, "p") {
                            // Candidate paragraph: remember where it starts.
                            para_start_offset = event_start;
                            nodes_before_para = node_counter;
                            para_depth = 1;
                            phase = Phase::InPara;
                        } else if is_w_element(name_str, "t") {
                            // Count <w:t> nodes in paragraphs before the target
                            // so node IDs stay document-sequential.
                            node_counter += 1;
                        }
                    }
                    Phase::InPara => {
                        para_depth += 1;

                        if is_w_element(name_str, "pPr") && para_depth == 2 {
                            collecting_p_pr = true;
                            p_pr_depth = 1;
                            // Include this start tag in pPr bytes.
                            let event_end = reader.buffer_position();
                            p_pr_bytes
                                .extend_from_slice(&xml[event_start as usize..event_end as usize]);
                        } else if collecting_p_pr {
                            p_pr_depth += 1;
                            let event_end = reader.buffer_position();
                            p_pr_bytes
                                .extend_from_slice(&xml[event_start as usize..event_end as usize]);
                        } else if is_w_element(name_str, "rPr") {
                            collecting_r_pr = true;
                            r_pr_depth = 1;
                            let event_end = reader.buffer_position();
                            r_pr_bytes
                                .extend_from_slice(&xml[event_start as usize..event_end as usize]);
                        } else if collecting_r_pr {
                            r_pr_depth += 1;
                            let event_end = reader.buffer_position();
                            r_pr_bytes
                                .extend_from_slice(&xml[event_start as usize..event_end as usize]);
                        } else if is_w_element(name_str, "t") {
                            node_counter += 1;
                        }
                    }
                    Phase::Done => {}
                }
            }
            Ok(Event::Empty(ref e)) => {
                let name = e.name();
                let name_str = name.as_ref();

                if phase == Phase::InPara {
                    let event_end = reader.buffer_position();
                    if collecting_p_pr {
                        p_pr_bytes
                            .extend_from_slice(&xml[event_start as usize..event_end as usize]);
                    } else if collecting_r_pr {
                        r_pr_bytes
                            .extend_from_slice(&xml[event_start as usize..event_end as usize]);
                    } else if is_w_element(name_str, "t") {
                        // Empty <w:t/> still counts as a node.
                        node_counter += 1;
                    }
                } else if phase == Phase::Scanning && is_w_element(name_str, "t") {
                    // Self-closing <w:t/> in a preceding paragraph — keep the
                    // document-sequential counter accurate.
                    node_counter += 1;
                }
            }
            Ok(Event::End(ref e)) => {
                let _name = e.name(); // consumed to advance reader; depth tracked by counter

                match phase {
                    Phase::InPara => {
                        let event_end = reader.buffer_position();

                        if collecting_p_pr {
                            p_pr_bytes
                                .extend_from_slice(&xml[event_start as usize..event_end as usize]);
                            p_pr_depth -= 1;
                            if p_pr_depth == 0 {
                                collecting_p_pr = false;
                            }
                        } else if collecting_r_pr {
                            r_pr_bytes
                                .extend_from_slice(&xml[event_start as usize..event_end as usize]);
                            r_pr_depth -= 1;
                            if r_pr_depth == 0 {
                                collecting_r_pr = false;
                            }
                        }

                        // Decrement for every closing tag — mirrors the increment
                        // on every opening tag in the InPara Start arm.
                        para_depth -= 1;

                        if para_depth == 0 {
                            // The outermost </w:p> has closed.  Check whether
                            // target_node_id was inside this paragraph.
                            let t_count_in_para = node_counter - nodes_before_para;
                            let target_in_para = target_node_id >= nodes_before_para
                                && target_node_id < nodes_before_para + t_count_in_para;

                            if target_in_para {
                                para_end_offset = event_end;
                                phase = Phase::Done;
                            } else {
                                // Wrong paragraph — reset and keep scanning.
                                p_pr_bytes.clear();
                                r_pr_bytes.clear();
                                phase = Phase::Scanning;
                            }
                        }
                    }
                    Phase::Done | Phase::Scanning => {}
                }
            }
            Ok(Event::Text(_)) | Ok(Event::CData(_)) | Ok(Event::Comment(_)) => {
                if phase == Phase::InPara && (collecting_p_pr || collecting_r_pr) {
                    let event_end = reader.buffer_position();
                    if collecting_p_pr {
                        p_pr_bytes
                            .extend_from_slice(&xml[event_start as usize..event_end as usize]);
                    } else {
                        r_pr_bytes
                            .extend_from_slice(&xml[event_start as usize..event_end as usize]);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(source) => {
                return Err(XmlError::Malformed {
                    part: part.to_owned(),
                    source,
                }
                .into());
            }
            Ok(_) => {}
        }

        buf.clear();
    }

    if phase != Phase::Done {
        return Err(XmlError::UnexpectedStructure {
            part: part.to_owned(),
            message: format!("paragraph containing <w:t> node {target_node_id} not found"),
        }
        .into());
    }

    Ok(ParsedParagraph {
        before: xml[..para_start_offset as usize].to_vec(),
        p_pr_bytes,
        r_pr_bytes,
        after: xml[para_end_offset as usize..].to_vec(),
    })
}

// ── Paragraph reconstruction ──────────────────────────────────────────────────

/// Emit a single `<w:p>` with the given segment text into `out`.
///
/// Structure:
/// ```xml
/// <w:p>
///   {p_pr_bytes}          <!-- may be empty -->
///   <w:r>
///     {r_pr_bytes}        <!-- may be empty -->
///     <w:t xml:space="preserve"?>{segment}</w:t>
///   </w:r>
/// </w:p>
/// ```
fn emit_paragraph(
    out: &mut Vec<u8>,
    p_pr_bytes: &[u8],
    r_pr_bytes: &[u8],
    // Already XML-escaped by the caller (inline.rs runs escape_text before
    // inserting into node_texts).
    segment: &str,
    preserve_whitespace: bool,
) -> crate::Result<()> {
    let w_ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

    let mut writer = Writer::new(Vec::new());

    // <w:p xmlns:w="...">
    let mut p_start = quick_xml::events::BytesStart::new("w:p");
    p_start.push_attribute(("xmlns:w", w_ns));
    writer
        .write_event(Event::Start(p_start))
        .map_err(std::io::Error::other)?;

    // Flush writer so far, inject raw pPr bytes, then continue.
    let mut bytes = writer.into_inner();
    bytes.extend_from_slice(p_pr_bytes);
    let mut writer = Writer::new(bytes);

    // <w:r>
    let r_start = quick_xml::events::BytesStart::new("w:r");
    writer
        .write_event(Event::Start(r_start))
        .map_err(std::io::Error::other)?;

    // Flush again, inject raw rPr bytes.
    let mut bytes = writer.into_inner();
    bytes.extend_from_slice(r_pr_bytes);
    let mut writer = Writer::new(bytes);

    // <w:t> — set xml:space="preserve" when segment has leading/trailing whitespace
    // or is empty (so Word doesn't silently discard it). Gated on preserve_whitespace
    // so users who opt out get Word's default normalisation instead.
    let mut t_start = quick_xml::events::BytesStart::new("w:t");
    if preserve_whitespace
        && (segment.is_empty()
            || segment.starts_with(char::is_whitespace)
            || segment.ends_with(char::is_whitespace))
    {
        t_start.push_attribute(("xml:space", "preserve"));
    }
    writer
        .write_event(Event::Start(t_start))
        .map_err(std::io::Error::other)?;

    // Text content — already XML-escaped.
    writer
        .write_event(Event::Text(quick_xml::events::BytesText::from_escaped(
            segment,
        )))
        .map_err(std::io::Error::other)?;

    // </w:t>
    writer
        .write_event(Event::End(quick_xml::events::BytesEnd::new("w:t")))
        .map_err(std::io::Error::other)?;

    // </w:r>
    writer
        .write_event(Event::End(quick_xml::events::BytesEnd::new("w:r")))
        .map_err(std::io::Error::other)?;

    // </w:p>
    writer
        .write_event(Event::End(quick_xml::events::BytesEnd::new("w:p")))
        .map_err(std::io::Error::other)?;

    out.extend_from_slice(&writer.into_inner());
    Ok(())
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    const NS: &str = r#" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

    fn doc(body: &str) -> Vec<u8> {
        format!(
            r#"<w:document{NS}><w:body>{body}</w:body></w:document>"#,
            NS = NS,
            body = body
        )
        .into_bytes()
    }

    fn simple_para(text: &str) -> String {
        format!(r#"<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"#)
    }

    // ── Two-line split ────────────────────────────────────────────────────────

    #[test]
    fn splits_into_two_paragraphs() {
        let xml = doc(&simple_para("{{name}}"));
        let result = split_paragraph_at_newlines(&xml, 0, "line1\nline2", true, "test").unwrap();
        let s = String::from_utf8(result).unwrap();

        // Two separate <w:p> elements.
        assert_eq!(s.matches("<w:p").count(), 2, "expected 2 <w:p> elements");
        assert!(s.contains("line1"), "first segment missing");
        assert!(s.contains("line2"), "second segment missing");
    }

    // ── Three-line split ──────────────────────────────────────────────────────

    #[test]
    fn splits_into_three_paragraphs() {
        let xml = doc(&simple_para("{{name}}"));
        let result = split_paragraph_at_newlines(&xml, 0, "a\nb\nc", true, "test").unwrap();
        let s = String::from_utf8(result).unwrap();

        assert_eq!(s.matches("<w:p").count(), 3);
        assert!(s.contains(">a<") || s.contains(">a<"));
        assert!(s.contains(">b<") || s.contains(">b<"));
        assert!(s.contains(">c<") || s.contains(">c<"));
    }

    // ── CRLF normalisation ────────────────────────────────────────────────────

    #[test]
    fn crlf_normalised_to_two_paragraphs() {
        let xml = doc(&simple_para("{{x}}"));
        let result = split_paragraph_at_newlines(&xml, 0, "line1\r\nline2", true, "test").unwrap();
        let s = String::from_utf8(result).unwrap();

        assert_eq!(s.matches("<w:p").count(), 2);
    }

    // ── pPr inheritance ───────────────────────────────────────────────────────

    #[test]
    fn p_pr_inherited_by_each_paragraph() {
        let para = r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t>{{x}}</w:t></w:r></w:p>"#;
        let xml = doc(para);
        let result = split_paragraph_at_newlines(&xml, 0, "first\nsecond", true, "test").unwrap();
        let s = String::from_utf8(result).unwrap();

        // Both produced paragraphs should contain the pPr.
        let p_pr_count = s.matches("<w:pPr>").count();
        assert_eq!(p_pr_count, 2, "each split paragraph must carry the pPr");
    }

    // ── rPr inheritance ───────────────────────────────────────────────────────

    #[test]
    fn r_pr_inherited_by_each_run() {
        let para = r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>{{x}}</w:t></w:r></w:p>"#;
        let xml = doc(para);
        let result = split_paragraph_at_newlines(&xml, 0, "bold1\nbold2", true, "test").unwrap();
        let s = String::from_utf8(result).unwrap();

        let r_pr_count = s.matches("<w:rPr>").count();
        assert_eq!(r_pr_count, 2, "each split run must carry the rPr");
    }

    // ── Before / after preserved ──────────────────────────────────────────────

    #[test]
    fn surrounding_paragraphs_preserved() {
        let body = format!(
            "{before}{target}{after}",
            before = simple_para("intro"),
            target = simple_para("{{name}}"),
            after = simple_para("outro"),
        );
        let xml = doc(&body);
        // node_id 0 = "intro", node_id 1 = "{{name}}", node_id 2 = "outro"
        let result = split_paragraph_at_newlines(&xml, 1, "A\nB", true, "test").unwrap();
        let s = String::from_utf8(result).unwrap();

        assert!(s.contains("intro"), "preceding paragraph lost");
        assert!(s.contains("outro"), "following paragraph lost");
        // The original single target paragraph is gone; two new ones appear.
        // Total: intro + A + B + outro = 4 <w:p>
        assert_eq!(s.matches("<w:p").count(), 4);
    }

    // ── Empty segment ─────────────────────────────────────────────────────────

    #[test]
    fn empty_segment_produces_empty_paragraph() {
        let xml = doc(&simple_para("{{x}}"));
        // "a\n\nb" → three segments: "a", "", "b"
        let result = split_paragraph_at_newlines(&xml, 0, "a\n\nb", true, "test").unwrap();
        let s = String::from_utf8(result).unwrap();

        assert_eq!(s.matches("<w:p").count(), 3);
        // The empty paragraph must have xml:space="preserve" on its <w:t>.
        assert!(
            s.contains(r#"xml:space="preserve""#),
            "empty segment must use xml:space=preserve"
        );
    }

    // ── node_id not found ─────────────────────────────────────────────────────

    #[test]
    fn unknown_node_id_returns_error() {
        let xml = doc(&simple_para("text"));
        let result = split_paragraph_at_newlines(&xml, 99, "irrelevant\ntext", true, "test");
        assert!(result.is_err(), "expected error for unknown node_id");
    }

    // ── No newline passthrough ────────────────────────────────────────────────

    #[test]
    fn single_segment_produces_one_paragraph() {
        let xml = doc(&simple_para("{{x}}"));
        let result = split_paragraph_at_newlines(&xml, 0, "no newline here", true, "test").unwrap();
        let s = String::from_utf8(result).unwrap();

        assert_eq!(s.matches("<w:p").count(), 1);
        assert!(s.contains("no newline here"));
    }

    // ── preserve_whitespace: false ────────────────────────────────────────────

    #[test]
    fn preserve_false_omits_xml_space_on_empty_segment() {
        let xml = doc(&simple_para("{{x}}"));
        // "a\n\nb" → empty middle segment; with preserve_whitespace=false the
        // attribute must not appear.
        let result = split_paragraph_at_newlines(&xml, 0, "a\n\nb", false, "test").unwrap();
        let s = String::from_utf8(result).unwrap();

        assert_eq!(s.matches("<w:p").count(), 3);
        assert!(!s.contains(r#"xml:space="preserve""#));
    }

    #[test]
    fn preserve_false_omits_xml_space_on_whitespace_segment() {
        let xml = doc(&simple_para("{{x}}"));
        let result =
            split_paragraph_at_newlines(&xml, 0, "  leading\nnormal", false, "test").unwrap();
        let s = String::from_utf8(result).unwrap();

        assert_eq!(s.matches("<w:p").count(), 2);
        assert!(!s.contains(r#"xml:space="preserve""#));
    }
}
