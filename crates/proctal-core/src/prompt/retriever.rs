//! Résumé / JD retriever (ported from `ContextRetriever.cs`) and keyword hints.

use std::collections::{HashMap, HashSet};

use crate::{ContextDocument, DocKind};

const CHUNK_CHARS: usize = 1000;
const CHUNK_STRIDE: usize = 800;
const MAX_PASSAGES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    pub source: String,
    pub text: String,
}

const STOPWORDS: [&str; 40] = [
    "the", "and", "what", "with", "this", "that", "how", "for", "your", "you", "did", "are", "was",
    "were", "have", "has", "had", "from", "will", "can", "our", "their", "they", "them", "about",
    "into", "such", "also", "any", "all", "but", "not", "who", "when", "where", "which", "should",
    "would", "could", "tell",
];

fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        let t = cur.trim_matches('.').to_string();
        cur.clear();
        if t.chars().count() >= 2 && !STOPWORDS.contains(&t.as_str()) {
            out.push(t);
        }
    };
    for c in text.chars() {
        if c.is_alphanumeric() || matches!(c, '+' | '#' | '.') {
            cur.extend(c.to_lowercase());
        } else {
            flush(&mut cur, &mut out);
        }
    }
    flush(&mut cur, &mut out);
    out
}

struct Chunk {
    passage: Passage,
    words: HashMap<String, u32>,
}

pub struct ContextRetriever {
    chunks: Vec<Chunk>,
}

impl ContextRetriever {
    pub fn new(docs: &[ContextDocument]) -> Self {
        let mut chunks = Vec::new();
        for doc in docs {
            let chars: Vec<char> = doc.text.chars().collect();
            let mut offset = 0;
            while offset < chars.len() {
                let end = (offset + CHUNK_CHARS).min(chars.len());
                let text: String = chars[offset..end].iter().collect();
                let mut words: HashMap<String, u32> = HashMap::new();
                for w in tokenize(&text) {
                    *words.entry(w).or_default() += 1;
                }
                chunks.push(Chunk {
                    passage: Passage {
                        source: doc.title.clone(),
                        text,
                    },
                    words,
                });
                offset += CHUNK_STRIDE;
            }
        }
        Self { chunks }
    }

    /// Up to eight best-matching passages, most relevant first, whose total length stays
    /// within `budget_chars`. Passages that don't score at all are never returned.
    pub fn retrieve(&self, question: &str, budget_chars: usize) -> Vec<Passage> {
        let mut query = tokenize(question);
        let mut seen = HashSet::new();
        query.retain(|q| seen.insert(q.clone()));
        if query.is_empty() || self.chunks.is_empty() {
            return Vec::new();
        }
        let n = self.chunks.len() as f64;
        let weights: Vec<f64> = query
            .iter()
            .map(|q| {
                let df = self
                    .chunks
                    .iter()
                    .filter(|c| c.words.contains_key(q))
                    .count() as f64;
                (1.0 + (n + 0.5) / (df + 0.5)).ln()
            })
            .collect();
        let mut ranked: Vec<(f64, usize)> = self
            .chunks
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let score = query
                    .iter()
                    .zip(&weights)
                    .map(|(q, w)| {
                        c.words
                            .get(q)
                            .map_or(0.0, |tf| w * *tf as f64 / (*tf as f64 + 1.2))
                    })
                    .sum::<f64>();
                (score, i)
            })
            .filter(|(s, _)| *s > 0.0)
            .collect();
        ranked.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.cmp(&b.1))
        });
        let mut used = 0;
        let mut out = Vec::new();
        for (_, i) in ranked.into_iter().take(MAX_PASSAGES) {
            let p = &self.chunks[i].passage;
            let len = p.text.chars().count();
            if used + len > budget_chars {
                continue;
            }
            used += len;
            out.push(p.clone());
        }
        out
    }
}

/// Words worth biasing the speech recogniser towards: frequent, tech-looking terms
/// from the user's documents, at most `max` of them.
pub fn keyword_hints(docs: &[ContextDocument], max: usize) -> Vec<String> {
    let mut counts: HashMap<String, (u32, bool)> = HashMap::new();
    for doc in docs {
        let mut cur = String::new();
        let mut words = Vec::new();
        for c in doc.text.chars().chain(std::iter::once(' ')) {
            if c.is_alphanumeric() || matches!(c, '+' | '#' | '.') {
                cur.push(c);
            } else if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
        }
        for w in words {
            let w = w.trim_matches('.').to_string();
            if w.chars().count() < 3 || w.chars().count() > 30 {
                continue;
            }
            let lower = w.to_lowercase();
            if STOPWORDS.contains(&lower.as_str()) {
                continue;
            }
            let has_upper = w.chars().any(|c| c.is_uppercase());
            let techy = w
                .chars()
                .any(|c| c.is_ascii_digit() || matches!(c, '+' | '#'))
                || (has_upper
                    && w.chars()
                        .skip(1)
                        .any(|c| c.is_uppercase() || c.is_ascii_digit()));
            let entry = counts.entry(lower).or_insert((0, false));
            entry.0 += 1;
            entry.1 |= techy || has_upper;
        }
    }
    let mut v: Vec<(String, u32)> = counts
        .into_iter()
        .filter(|(_, (_, special))| *special)
        .map(|(w, (n, _))| (w, n))
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v.into_iter().take(max).map(|(w, _)| w).collect()
}

/// Résumé and job-description text trimmed to share `budget_chars`, for practice
/// question generation. Résumé first, then the JD, then notes.
pub fn document_overview(docs: &[ContextDocument], budget_chars: usize) -> String {
    let mut sorted: Vec<&ContextDocument> =
        docs.iter().filter(|d| !d.text.trim().is_empty()).collect();
    sorted.sort_by_key(|d| match d.kind {
        DocKind::Resume => 0,
        DocKind::JobDescription => 1,
        DocKind::Notes => 2,
    });
    if sorted.is_empty() {
        return String::new();
    }
    let share = budget_chars / sorted.len();
    sorted
        .iter()
        .map(|d| {
            let label = match d.kind {
                DocKind::Resume => "RESUME",
                DocKind::JobDescription => "JOB DESCRIPTION",
                DocKind::Notes => "NOTES",
            };
            let text: String = d.text.trim().chars().take(share).collect();
            format!("[{label}: {}]\n{text}", d.title)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn doc(title: &str, kind: DocKind, text: &str) -> ContextDocument {
        ContextDocument {
            id: Uuid::new_v4(),
            title: title.into(),
            kind,
            text: text.into(),
            imported_at: 0,
        }
    }

    #[test]
    fn picks_the_relevant_chunk_first() {
        let filler = "Lorem ipsum dolor sit amet consectetur. ".repeat(40);
        let text = format!("{filler}Built a Kafka pipeline processing events with Rust. {filler}Managed a team of five engineers in Berlin. {filler}");
        let r = ContextRetriever::new(&[doc("Resume", DocKind::Resume, &text)]);
        let got = r.retrieve("Tell me about your Kafka experience", 5000);
        assert!(!got.is_empty());
        assert!(got[0].text.contains("Kafka"));
        assert_eq!(got[0].source, "Resume");
    }

    #[test]
    fn respects_the_char_budget_and_skips_irrelevant() {
        let text = "rust ".repeat(1000);
        let r = ContextRetriever::new(&[doc("JD", DocKind::JobDescription, &text)]);
        let got = r.retrieve("rust", 1500);
        assert!(!got.is_empty() && got.len() < 6);
        assert!(got.iter().map(|p| p.text.chars().count()).sum::<usize>() <= 1500);
        assert!(r.retrieve("zebra", 5000).is_empty());
        assert!(r.retrieve("", 5000).is_empty());
    }

    #[test]
    fn hints_prefer_tech_terms() {
        let d = doc("R", DocKind::Resume, "Senior engineer. Used PostgreSQL, C++, Kubernetes, TypeScript and gRPC. worked on teams with people. Kubernetes again.");
        let h = keyword_hints(&[d], 5);
        assert_eq!(h[0], "kubernetes");
        assert!(h.contains(&"c++".to_string()) && h.contains(&"grpc".to_string()));
        assert!(!h.contains(&"people".to_string()));
        assert!(keyword_hints(&[], 5).is_empty());
    }

    #[test]
    fn overview_orders_documents_and_budgets() {
        let docs = vec![
            doc("JD", DocKind::JobDescription, &"j".repeat(500)),
            doc("CV", DocKind::Resume, &"r".repeat(500)),
        ];
        let o = document_overview(&docs, 200);
        assert!(o.find("RESUME").unwrap() < o.find("JOB DESCRIPTION").unwrap());
        assert!(o.matches('r').count() + o.matches('j').count() >= 200);
    }
}
