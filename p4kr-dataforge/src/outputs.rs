//! List of outputs (one file per record path), safe paths and rendering of an output.

use crate::record::{self, Halt};
use crate::{Db, Owners, RecordError};
use p4kr_xmlwrite::{Child, Doc, Element, Profile, WriteError, write};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

/// An output: relative path (text of the records) and the records that fill it, in record order.
/// Never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub path: String,
    pub records: Vec<u32>,
}

impl Output {
    /// Several records hold this path: they are written together under a `SHARED_ROOT` element.
    pub fn is_shared(&self) -> bool {
        self.records.len() > 1
    }
}

/// Root of a file whose path several records hold, as unforge 4.0.93 writes it, with `__path`.
pub const SHARED_ROOT: &str = "Records";

/// Marker of a .NET call stack written in an attribute (field error text), on both sides.
const TRACE_MARK: &[u8] = b"&#xA;   at ";

impl Db<'_> {
    /// Order of the reference's save: records in order, a path already seen keeps its
    /// place and gains the record.
    pub fn outputs(&self) -> Vec<Output> {
        let mut list: Vec<Output> = Vec::new();
        let mut seen: HashMap<String, usize> = HashMap::new();
        for record in 0..self.record_count() as u32 {
            // Invariant: `open` checked every path (`RecordPath`), so reading cannot fail;
            // in a production build, an unreadable record would simply be skipped.
            let path = self.record_def(record).and_then(|r| self.text(r.path).ok());
            debug_assert!(path.is_some(), "path of record {record} unreadable");
            let Some(path) = path else {
                continue;
            };
            match seen.get(&path) {
                Some(&k) => list[k].records.push(record),
                None => {
                    seen.insert(path.clone(), list.len());
                    list.push(Output {
                        path,
                        records: vec![record],
                    });
                }
            }
        }
        list
    }

    /// XML of the output, `None` when the reference writes no file.
    pub fn render(&self, o: &Output) -> Result<Option<Vec<u8>>, RecordError> {
        self.render_with(o, None)
    }

    /// `render`, weak pointers to an instance of `owners` naming its owner (`--stable-pointers`).
    pub fn render_with(
        &self,
        o: &Output,
        owners: Option<&Owners>,
    ) -> Result<Option<Vec<u8>>, RecordError> {
        if safe_relative(&o.path).is_none() {
            return Err(RecordError::UnsafePath);
        }
        let mut docs = Vec::with_capacity(o.records.len());
        for &index in &o.records {
            let doc = record::record_doc(self, index, owners).map_err(|h| match h {
                Halt::Size => RecordError::TooLarge,
                Halt::Work => RecordError::TooMuchWork,
            })?;
            docs.extend(doc);
        }
        let doc = if o.is_shared() {
            shared_doc(&o.path, docs)
        } else {
            docs.pop()
        };
        let Some(doc) = doc else {
            return Ok(None);
        };
        let mut out = Vec::new();
        write(&doc, Profile::DataForge, &mut out).map_err(|e| match e {
            WriteError::TooLarge => RecordError::TooLarge,
            WriteError::Name(_) => RecordError::BadName,
            WriteError::NoRoot | WriteError::CDataEnd => RecordError::Write,
        })?;
        Ok(Some(out))
    }
}

/// The records of a shared path under one `SHARED_ROOT` root, `None` if none of them writes anything
/// (the reference then writes no file). Each record's tree is moved into one arena, its indices shifted.
fn shared_doc<'a>(path: &str, docs: Vec<Doc<'a>>) -> Option<Doc<'a>> {
    let mut elements = vec![Element {
        name: Cow::Borrowed(SHARED_ROOT),
        attrs: vec![(Cow::Borrowed("__path"), Cow::Owned(path.to_owned()))],
        children: Vec::new(),
    }];
    let mut roots = Vec::with_capacity(docs.len());
    for doc in docs {
        let Some(root) = doc.root else {
            continue;
        };
        let base = elements.len();
        roots.push(Child::Element(base + root));
        elements.extend(doc.elements.into_iter().map(|mut el| {
            for child in &mut el.children {
                if let Child::Element(k) = child {
                    *k += base;
                }
            }
            el
        }));
    }
    if roots.is_empty() {
        return None;
    }
    elements[0].children = roots;
    Some(Doc {
        elements,
        root: Some(0),
    })
}

/// Relative path under the output folder: `None` if it is empty, absolute, or has a `..` component.
/// Only `/` separates: `\` is a file-name character, as for the reference on Linux.
pub fn safe_relative(path: &str) -> Option<&Path> {
    if path.is_empty() || path.starts_with('/') || path.split('/').any(|c| c == "..") {
        return None;
    }
    Some(Path::new(path))
}

/// The output contains a field error text with its call stack (not reproducible: the reference then
/// compares only the presence of the marker).
pub fn has_trace(xml: &[u8]) -> bool {
    xml.windows(TRACE_MARK.len()).any(|w| w == TRACE_MARK)
}
