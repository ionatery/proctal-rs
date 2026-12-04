//! `history.jsonl`: append-only, one `HistoryEntry` per line.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use uuid::Uuid;

use super::{private_options, storage_err, write_atomic};
use crate::{HistoryEntry, HistorySink, Result};

pub struct HistoryStore {
    path: PathBuf,
    gate: Mutex<()>,
}

impl HistoryStore {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self { path: dir.as_ref().join("history.jsonl"), gate: Mutex::new(()) }
    }

    /// Newest first. Malformed lines (for example a torn final write) are skipped.
    pub fn list(&self, offset: usize, limit: usize) -> Result<Vec<HistoryEntry>> {
        let _g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        let mut all = self.read_all()?;
        all.reverse();
        Ok(all.into_iter().skip(offset).take(limit).collect())
    }

    pub fn read(&self, id: Uuid) -> Result<Option<HistoryEntry>> {
        let _g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        Ok(self.read_all()?.into_iter().find(|e| e.id == id))
    }

    pub fn count(&self) -> Result<usize> {
        let _g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        Ok(self.read_all()?.len())
    }

    /// Removes one entry (rewrites the file atomically).
    pub fn delete(&self, id: Uuid) -> Result<()> {
        let _g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        let kept: Vec<HistoryEntry> = self.read_all()?.into_iter().filter(|e| e.id != id).collect();
        let mut buf = Vec::new();
        for e in &kept {
            buf.extend(serde_json::to_vec(e).map_err(|e| storage_err("encode history", e))?);
            buf.push(b'\n');
        }
        write_atomic(&self.path, &buf)
    }

    pub fn clear(&self) -> Result<()> {
        let _g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(storage_err("clear history", e)),
        }
    }

    fn read_all(&self) -> Result<Vec<HistoryEntry>> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(storage_err("read history", e)),
        };
        Ok(text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect())
    }
}

impl HistorySink for HistoryStore {
    fn append(&self, entry: &HistoryEntry) -> Result<()> {
        let mut line = serde_json::to_vec(entry).map_err(|e| storage_err("encode history", e))?;
        line.push(b'\n');
        let _g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| storage_err("create data folder", e))?;
        }
        // A single write_all of one line keeps appends whole even if the process dies.
        let mut f = private_options()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| storage_err("open history", e))?;
        f.write_all(&line).map_err(|e| storage_err("append history", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HistoryKind;

    fn entry(q: &str, at: i64) -> HistoryEntry {
        HistoryEntry { id: Uuid::new_v4(), at_ms: at, kind: HistoryKind::Answer, question: q.into(), answer: "a\nmultiline".into(), feedback: None }
    }

    #[test]
    fn appends_lists_newest_first_and_pages() {
        let dir = tempfile::tempdir().unwrap();
        let s = HistoryStore::new(dir.path());
        assert!(s.list(0, 10).unwrap().is_empty());
        for i in 0..5 {
            s.append(&entry(&format!("q{i}"), i)).unwrap();
        }
        let page = s.list(1, 2).unwrap();
        assert_eq!(page.iter().map(|e| e.question.as_str()).collect::<Vec<_>>(), ["q3", "q2"]);
        assert_eq!(s.count().unwrap(), 5);
        let text = std::fs::read_to_string(dir.path().join("history.jsonl")).unwrap();
        assert_eq!(text.lines().count(), 5, "one JSON object per line even with newlines in text");
    }

    #[test]
    fn torn_line_is_skipped_and_reads_by_id_and_delete_work() {
        let dir = tempfile::tempdir().unwrap();
        let s = HistoryStore::new(dir.path());
        let a = entry("a", 1);
        let b = entry("b", 2);
        s.append(&a).unwrap();
        s.append(&b).unwrap();
        let path = dir.path().join("history.jsonl");
        let mut t = std::fs::read_to_string(&path).unwrap();
        t.push_str("{\"id\":\"half");
        std::fs::write(&path, t).unwrap();
        assert_eq!(s.list(0, 10).unwrap().len(), 2);
        assert_eq!(s.read(a.id).unwrap().unwrap().question, "a");
        s.delete(a.id).unwrap();
        assert_eq!(s.list(0, 10).unwrap().len(), 1);
        s.clear().unwrap();
        assert!(s.list(0, 10).unwrap().is_empty());
        s.clear().unwrap();
    }
}
