//! In-memory `PackageSource` implementation for tests and embedded scenarios.

use std::collections::HashMap;

use crate::Result;
use crate::package::PackageSource;

/// A DOCX package stored entirely in memory.
///
/// Useful for:
/// - Unit and integration tests that don't touch the file system
/// - Constructing minimal DOCX packages programmatically
/// - Verifying that higher-level code is decoupled from ZIP storage
///
/// # Example
///
/// ```rust
/// use docx_templating::package::{InMemoryPackageSource, PackageSource};
///
/// let mut source = InMemoryPackageSource::new();
/// source.add_part("word/document.xml", b"<root/>".to_vec());
///
/// assert!(source.contains_part("word/document.xml").unwrap());
/// assert_eq!(
///     source.read_part("word/document.xml").unwrap().unwrap(),
///     b"<root/>"
/// );
/// ```
#[derive(Debug, Default)]
pub struct InMemoryPackageSource {
    parts: HashMap<String, Vec<u8>>,
}

impl InMemoryPackageSource {
    /// Create an empty in-memory package.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace a part with the given raw bytes.
    ///
    /// `name` should use forward slashes and must not start with `/`.
    pub fn add_part(&mut self, name: impl Into<String>, data: Vec<u8>) {
        self.parts.insert(name.into(), data);
    }

    /// Remove a part, returning its data if it existed.
    pub fn remove_part(&mut self, name: &str) -> Option<Vec<u8>> {
        self.parts.remove(name)
    }

    /// Return the number of parts currently in this package.
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Return `true` if this package contains no parts.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

impl PackageSource for InMemoryPackageSource {
    fn part_names(&self) -> Result<Vec<String>> {
        let mut names: Vec<String> = self.parts.keys().cloned().collect();
        names.sort(); // deterministic ordering for tests
        Ok(names)
    }

    fn contains_part(&self, name: &str) -> Result<bool> {
        Ok(self.parts.contains_key(name))
    }

    fn read_part(&self, name: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.parts.get(name).cloned())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use super::*;

    fn minimal_source() -> InMemoryPackageSource {
        let mut s = InMemoryPackageSource::new();
        s.add_part("[Content_Types].xml", b"<ct/>".to_vec());
        s.add_part("_rels/.rels", b"<rels/>".to_vec());
        s.add_part("word/document.xml", b"<doc/>".to_vec());
        s
    }

    #[test]
    fn new_is_empty() {
        let s = InMemoryPackageSource::new();
        assert!(s.is_empty());
        assert_eq!(s.len(), 0);
        assert_eq!(s.part_names().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn add_and_list_parts() {
        let s = minimal_source();
        let names = s.part_names().unwrap();
        assert_eq!(
            names,
            vec!["[Content_Types].xml", "_rels/.rels", "word/document.xml",]
        );
    }

    #[test]
    fn contains_part_true_for_known() {
        let s = minimal_source();
        assert!(s.contains_part("word/document.xml").unwrap());
        assert!(s.contains_part("[Content_Types].xml").unwrap());
    }

    #[test]
    fn contains_part_false_for_unknown() {
        let s = minimal_source();
        assert!(!s.contains_part("word/header1.xml").unwrap());
        assert!(!s.contains_part("").unwrap());
    }

    #[test]
    fn read_part_returns_bytes() {
        let s = minimal_source();
        assert_eq!(
            s.read_part("word/document.xml").unwrap().unwrap(),
            b"<doc/>"
        );
    }

    #[test]
    fn read_part_returns_none_for_unknown() {
        let s = minimal_source();
        assert!(s.read_part("word/missing.xml").unwrap().is_none());
    }

    #[test]
    fn add_part_overwrites_existing() {
        let mut s = InMemoryPackageSource::new();
        s.add_part("word/document.xml", b"first".to_vec());
        s.add_part("word/document.xml", b"second".to_vec());
        assert_eq!(
            s.read_part("word/document.xml").unwrap().unwrap(),
            b"second"
        );
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn remove_part_returns_data() {
        let mut s = minimal_source();
        let data = s.remove_part("word/document.xml");
        assert_eq!(data.unwrap(), b"<doc/>");
        assert!(!s.contains_part("word/document.xml").unwrap());
    }

    #[test]
    fn part_names_are_sorted() {
        let mut s = InMemoryPackageSource::new();
        s.add_part("word/document.xml", vec![]);
        s.add_part("[Content_Types].xml", vec![]);
        s.add_part("_rels/.rels", vec![]);
        let names = s.part_names().unwrap();
        let mut expected = names.clone();
        expected.sort();
        assert_eq!(names, expected);
    }
}
