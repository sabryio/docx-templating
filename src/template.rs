//! Template loading and rendering orchestration.

use crate::Result;
use crate::adapters::docx::{parse_part, serialize};
use crate::context::Context;
use crate::docx::parts::DOCUMENT;
use crate::domain::binding::{BoundTemplate, bind};
use crate::domain::document::Document;
use crate::domain::engine::{RenderError, evaluate};
use crate::domain::plan::apply;
use crate::options::TemplateOptions;
use crate::package::{PackageSource, PackageWriter, ZipPackageSource, ZipPackageWriter};
use crate::rendered::RenderedDocument;
use std::io::Read;
use std::path::Path;

/// A DOCX template ready for rendering.
///
/// The template is loaded once and can be rendered multiple times
/// with different contexts. Parsing and validation happen at load time.
///
/// # Examples
///
/// ```no_run
/// use docx_templater::Template;
/// use serde_json::json;
///
/// # fn example() -> docx_templater::Result<()> {
/// let template = Template::from_path("template.docx")?;
/// let rendered = template.render(json!({"name": "Ada"}))?;
/// rendered.write_to_file("output.docx")?;
/// # Ok(())
/// # }
/// ```
pub struct Template<S: PackageSource> {
    source: S,
    options: TemplateOptions,
    document: Document,
    bound: BoundTemplate,
}

impl<S: PackageSource + std::fmt::Debug> std::fmt::Debug for Template<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Template")
            .field("source", &self.source)
            .field("options", &self.options)
            .field("paragraphs", &self.bound.paragraphs().len())
            .field("blocks", &self.bound.blocks().len())
            .finish()
    }
}

impl Template<ZipPackageSource> {
    /// Load a template from a file path.
    ///
    /// # Errors
    ///
    /// Returns error if:
    /// - File cannot be opened
    /// - ZIP is invalid
    /// - Required DOCX parts are missing
    /// - Template syntax is invalid
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self> {
        let source = ZipPackageSource::from_path(path)?;
        Self::from_source(source)
    }

    /// Load a template from a reader.
    ///
    /// # Errors
    ///
    /// Returns error if:
    /// - Reader cannot be read
    /// - ZIP is invalid
    /// - Required DOCX parts are missing
    /// - Template syntax is invalid
    pub fn from_reader(reader: impl Read) -> Result<Self> {
        let source = ZipPackageSource::from_reader(reader)?;
        Self::from_source(source)
    }

    /// Load a template from raw bytes.
    ///
    /// # Errors
    ///
    /// Returns error if:
    /// - Bytes are not a valid ZIP
    /// - Required DOCX parts are missing
    /// - Template syntax is invalid
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        let source = ZipPackageSource::from_bytes(bytes)?;
        Self::from_source(source)
    }
}

impl<S: PackageSource> Template<S> {
    /// Create a template from any package source.
    ///
    /// This is the main initialization path. It:
    /// 1. Validates the package structure
    /// 2. Reads word/document.xml
    /// 3. Parses the part into the document tree
    /// 4. Binds the template syntax to the tree
    pub fn from_source(source: S) -> Result<Self> {
        // Validate package structure
        let part_names = source.part_names()?;
        crate::docx::validate_package(&part_names)?;

        // Read document.xml
        let doc_xml = source.read_part(DOCUMENT)?.ok_or_else(|| {
            crate::package::PackageError::MissingRequiredPart(DOCUMENT.to_string())
        })?;

        // Parse the part into a lossless tree, then bind the template syntax.
        let document = parse_part(&doc_xml, DOCUMENT).map_err(crate::error::XmlError::from)?;
        let bound = bind(&document, DOCUMENT)?;

        Ok(Self {
            source,
            options: TemplateOptions::default(),
            document,
            bound,
        })
    }

    /// Set rendering options.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use docx_templater::{Template, TemplateOptions, MissingValuePolicy};
    /// # fn example() -> docx_templater::Result<()> {
    /// let template = Template::from_path("template.docx")?
    ///     .with_options(TemplateOptions::default()
    ///         .missing_value_policy(MissingValuePolicy::Empty));
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_options(mut self, options: TemplateOptions) -> Self {
        self.options = options;
        self
    }

    /// Render the template with the given context.
    ///
    /// Evaluates all variable placeholders against the context and generates
    /// a new DOCX document with replacements applied.
    ///
    /// # Errors
    ///
    /// Returns error if:
    /// - Context resolution fails
    /// - Missing variables (with Error policy)
    /// - XML rewriting fails
    /// - ZIP writing fails
    pub fn render(&self, context: impl Into<Context>) -> Result<RenderedDocument> {
        let context = context.into();

        // Evaluate the bound template into a resolved plan.
        let plan = evaluate(&self.document, &self.bound, &context, &self.options)?;

        // Apply the plan to a copy of the tree, then serialize the rendered part.
        let root = apply(self.document.root(), &plan, self.document.word_prefix())
            .map_err(RenderError::from)?;
        let rendered_document = Document::new(
            self.document.prolog().to_vec(),
            root,
            self.document.epilogue().to_vec(),
            self.document.word_prefix().to_owned(),
        );
        let modified_xml = serialize(&rendered_document);

        // Create output package
        let mut output_bytes = Vec::new();
        {
            let cursor = std::io::Cursor::new(&mut output_bytes);
            let mut writer = ZipPackageWriter::new(cursor);

            // Write modified document.xml
            writer.write_part(DOCUMENT, &modified_xml)?;

            // Copy all other parts verbatim
            for part_name in self.source.part_names()? {
                if part_name != DOCUMENT {
                    writer.copy_part(&self.source, &part_name)?;
                }
            }

            writer.finish()?;
        }

        Ok(RenderedDocument::new(output_bytes))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::package::InMemoryPackageSource;
    use serde_json::json;

    fn make_test_template(logical_text: &str) -> Template<InMemoryPackageSource> {
        let mut source = InMemoryPackageSource::new();

        // Add required DOCX parts
        source.add_part(
            "[Content_Types].xml",
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#.to_vec(),
        );
        source.add_part(
            "_rels/.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#.to_vec(),
        );

        // Add document.xml with the template text
        let doc_xml = format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>{}</w:t></w:r></w:p></w:body></w:document>"#,
            logical_text
        );
        source.add_part("word/document.xml", doc_xml.into_bytes());

        Template::from_source(source).unwrap()
    }

    #[test]
    fn from_source_validates_package() {
        let source = InMemoryPackageSource::new();
        let result = Template::from_source(source);
        assert!(result.is_err());
    }

    #[test]
    fn from_source_parses_ast() {
        let template = make_test_template("Hello {{name}}!");
        let inline = template.bound.inline();
        assert_eq!(inline.len(), 1);
        assert_eq!(inline[0].nodes.len(), 3); // Text, Variable, Text
    }

    #[test]
    fn with_options_sets_config() {
        let template = make_test_template("{{name}}").with_options(
            TemplateOptions::default()
                .missing_value_policy(crate::options::MissingValuePolicy::Empty),
        );

        assert_eq!(
            template.options.missing_value_policy,
            crate::options::MissingValuePolicy::Empty
        );
    }

    #[test]
    fn render_replaces_variable() {
        let template = make_test_template("Hello {{name}}!");
        let rendered = template.render(json!({"name": "Ada"})).unwrap();

        // The output is a complete DOCX (ZIP) file, not raw XML
        // To verify, we need to extract document.xml from the ZIP
        use std::io::Cursor;
        use zip::ZipArchive;

        let cursor = Cursor::new(rendered.as_bytes());
        let mut archive = ZipArchive::new(cursor).unwrap();
        let mut doc_file = archive.by_name("word/document.xml").unwrap();

        let mut doc_xml = String::new();
        std::io::Read::read_to_string(&mut doc_file, &mut doc_xml).unwrap();

        assert!(doc_xml.contains("Hello Ada!"));
    }

    #[test]
    fn render_handles_missing_with_error_policy() {
        let template = make_test_template("Hello {{missing}}!");
        let result = template.render(json!({}));
        assert!(result.is_err());
    }

    #[test]
    fn render_handles_missing_with_empty_policy() {
        let template = make_test_template("Hello {{missing}}!").with_options(
            TemplateOptions::default()
                .missing_value_policy(crate::options::MissingValuePolicy::Empty),
        );

        let rendered = template.render(json!({})).unwrap();

        // Extract document.xml from the ZIP
        use std::io::Cursor;
        use zip::ZipArchive;

        let cursor = Cursor::new(rendered.as_bytes());
        let mut archive = ZipArchive::new(cursor).unwrap();
        let mut doc_file = archive.by_name("word/document.xml").unwrap();

        let mut doc_xml = String::new();
        std::io::Read::read_to_string(&mut doc_file, &mut doc_xml).unwrap();

        assert!(doc_xml.contains("Hello !"));
    }
}
