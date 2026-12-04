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
        Self {
            path: dir.as_ref().join("history.jsonl"),
            gate: Mutex::new(()),
        }
    }

    /// Newest first. Malformed lines (for example a torn final write) are skipped.
    pub fn list(&self, offset: usize, limit: usize) -> Result<Vec<HistoryEntry>> {
        let _g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        let mut all = self.read_all()?;
        all.reverse();
        Ok(all.into_iter().skip(offset).take(limit).collect())
    }

    /// Newest first, keeping entries whose question, answer or feedback contains `query`
    /// (case-insensitive). A blank query matches everything.
    pub fn search(&self, query: &str, offset: usize, limit: usize) -> Result<Vec<HistoryEntry>> {
        let q = query.trim().to_lowercase();
        let _g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        let mut all = self.read_all()?;
        all.reverse();
        Ok(all
            .into_iter()
            .filter(|e| q.is_empty() || matches(e, &q))
            .skip(offset)
            .take(limit)
            .collect())
    }

    /// Removes one entry (rewrites the file atomically).
    pub fn delete(&self, id: Uuid) -> Result<()> {
        let _g = self.gate.lock().unwrap_or_else(|p| p.into_inner());
        let kept: Vec<HistoryEntry> = self
            .read_all()?
            .into_iter()
            .filter(|e| e.id != id)
            .collect();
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

/// `q` must already be lower-case.
fn matches(e: &HistoryEntry, q: &str) -> bool {
    let has = |s: &str| s.to_lowercase().contains(q);
    has(&e.question)
        || has(&e.answer)
        || e.feedback.as_ref().is_some_and(|f| {
            has(&f.model_answer)
                || f.worked.iter().chain(&f.improve).any(|s| has(s))
                || f.scores.iter().any(|s| has(&s.criterion) || has(&s.note))
        })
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
        f.write_all(&line)
            .map_err(|e| storage_err("append history", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HistoryKind;

    fn entry(q: &str, at: i64) -> HistoryEntry {
        HistoryEntry {
            id: Uuid::new_v4(),
            at_ms: at,
            kind: HistoryKind::Answer,
            question: q.into(),
            answer: "a\nmultiline".into(),
            feedback: None,
        }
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
        assert_eq!(
            page.iter().map(|e| e.question.as_str()).collect::<Vec<_>>(),
            ["q3", "q2"]
        );
        assert_eq!(s.list(0, usize::MAX).unwrap().len(), 5);
        let text = std::fs::read_to_string(dir.path().join("history.jsonl")).unwrap();
        assert_eq!(
            text.lines().count(),
            5,
            "one JSON object per line even with newlines in text"
        );
    }

    #[test]
    fn search_is_case_insensitive_covers_feedback_and_pages() {
        let dir = tempfile::tempdir().unwrap();
        let s = HistoryStore::new(dir.path());
        s.append(&entry("Tell me about Kubernetes", 1)).unwrap();
        let mut fb = entry("unrelated", 2);
        fb.feedback = Some(crate::PracticeFeedback {
            question_index: 1,
            scores: vec![],
            worked: vec!["Clear KUBERNETES story".into()],
            improve: vec![],
            model_answer: String::new(),
        });
        s.append(&fb).unwrap();
        s.append(&entry("other", 3)).unwrap();
        let hits = s.search("  kubernetes ", 0, 10).unwrap();
        assert_eq!(hits.iter().map(|e| e.at_ms).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(s.search("kubernetes", 1, 10).unwrap().len(), 1);
        assert_eq!(s.search("", 0, 10).unwrap().len(), 3);
        assert!(s.search("zzz", 0, 10).unwrap().is_empty());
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
        assert_eq!(
            s.list(0, 10)
                .unwrap()
                .iter()
                .find(|e| e.id == a.id)
                .unwrap()
                .question,
            "a"
        );
        s.delete(a.id).unwrap();
        assert_eq!(s.list(0, 10).unwrap().len(), 1);
        s.clear().unwrap();
        assert!(s.list(0, 10).unwrap().is_empty());
        s.clear().unwrap();
    }
}
