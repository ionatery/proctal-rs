//! `documents.json`: the user's résumé / JD / notes.

use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::{quarantine, storage_err, write_atomic};
use crate::{ContextDocument, Result};

pub struct DocumentsStore {
    path: PathBuf,
}

impl DocumentsStore {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self { path: dir.as_ref().join("documents.json") }
    }

    pub fn load(&self) -> Result<Vec<ContextDocument>> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(storage_err("read documents", e)),
        };
        match serde_json::from_str(&text) {
            Ok(v) => Ok(v),
            Err(_) => {
                quarantine(&self.path);
                Ok(Vec::new())
            }
        }
    }

    pub fn save(&self, docs: &[ContextDocument]) -> Result<()> {
        let json = serde_json::to_vec_pretty(docs).map_err(|e| storage_err("encode documents", e))?;
        write_atomic(&self.path, &json)
    }

    /// Inserts or replaces by id and saves. Returns the new list.
    pub fn upsert(&self, doc: ContextDocument) -> Result<Vec<ContextDocument>> {
        let mut docs = self.load()?;
        match docs.iter_mut().find(|d| d.id == doc.id) {
            Some(slot) => *slot = doc,
            None => docs.push(doc),
        }
        self.save(&docs)?;
        Ok(docs)
    }

    pub fn remove(&self, id: Uuid) -> Result<Vec<ContextDocument>> {
        let mut docs = self.load()?;
        docs.retain(|d| d.id != id);
        self.save(&docs)?;
        Ok(docs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DocKind;

    fn doc(title: &str) -> ContextDocument {
        ContextDocument { id: Uuid::new_v4(), title: title.into(), kind: DocKind::Resume, text: "text".into(), imported_at: 1 }
    }

    #[test]
    fn upsert_replace_remove() {
        let dir = tempfile::tempdir().unwrap();
        let s = DocumentsStore::new(dir.path());
        assert!(s.load().unwrap().is_empty());
        let mut a = doc("a");
        s.upsert(a.clone()).unwrap();
        s.upsert(doc("b")).unwrap();
        a.text = "edited".into();
        let all = s.upsert(a.clone()).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(s.load().unwrap()[0].text, "edited");
        assert_eq!(s.remove(a.id).unwrap().len(), 1);
    }

    #[test]
    fn corrupt_file_is_quarantined() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("documents.json"), "[[").unwrap();
        assert!(DocumentsStore::new(dir.path()).load().unwrap().is_empty());
    }
}
