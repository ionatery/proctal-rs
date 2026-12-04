//! Transcript buffer, question assembler and rolling conversation context (A1b).
//!
//! Behaviour ported from the C# reference (`TranscriptBuffer.cs`): partial results
//! replace the turn text, a final closes the turn, finished turns never change again,
//! and the interviewer's final fragments are merged into one question once the
//! speaker has been quiet for 1.5 s.

pub mod conversation;
pub mod filter;
pub mod math;

use std::collections::HashMap;

use crate::{CaptionTurn, Speaker, TranscriptionEvent};

pub use conversation::{trim_middle, Conversation, Exchange};

/// Turns kept in memory (oldest dropped first).
const MAX_TURNS: usize = 300;

/// Interviewer finals closer together than this are one question (recognisers split a
/// sentence at every short pause); it is also the quiet time before auto-answer fires.
pub const QUESTION_QUIET_MS: u64 = 1500;

#[derive(Debug, Default)]
pub struct TranscriptBuffer {
    next_id: u64,
    turns: Vec<CaptionTurn>,
    index: HashMap<(Speaker, String), u64>,
}

impl TranscriptBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies one transcription event. Returns the updated turn when something
    /// visible changed. `Partial` carries the full text so far; `Final` the finished text.
    /// Empty, punctuation-only and wrong-script text (see [`filter::is_noise`]) never creates
    /// a turn; a noise final only closes a turn that already shows real text.
    pub fn accept(
        &mut self,
        speaker: Speaker,
        event: &TranscriptionEvent,
        now_ms: i64,
        language: &str,
    ) -> Option<CaptionTurn> {
        let (item_id, text, is_final) = match event {
            TranscriptionEvent::Partial { item_id, text } => (item_id, text, false),
            TranscriptionEvent::Final { item_id, text } => (item_id, text, true),
            _ => return None,
        };
        if item_id.is_empty() {
            return None;
        }
        let key = (speaker, item_id.clone());
        let text = text.trim();
        if text.is_empty() && !is_final {
            // Reserve the item's place (ids follow item order) without showing anything yet.
            if !self.index.contains_key(&key) {
                self.insert_turn(speaker, key, now_ms);
            }
            return None;
        }
        if filter::is_noise(text, language) {
            if !is_final {
                return None;
            }
            let id = *self.index.get(&key)?;
            let turn = self.turns.iter_mut().find(|t| t.id == id)?;
            if turn.is_final || turn.text.is_empty() {
                return None;
            }
            turn.is_final = true;
            return Some(turn.clone());
        }
        let id = match self.index.get(&key) {
            Some(id) => *id,
            None => self.insert_turn(speaker, key, now_ms),
        };
        let turn = self.turns.iter_mut().find(|t| t.id == id)?;
        if turn.is_final {
            return None;
        }
        if turn.text == text && turn.is_final == is_final {
            return None;
        }
        turn.text = text.to_string();
        turn.is_final = is_final;
        Some(turn.clone())
    }

    fn insert_turn(&mut self, speaker: Speaker, key: (Speaker, String), now_ms: i64) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.index.insert(key, id);
        self.turns.push(CaptionTurn {
            id,
            speaker,
            text: String::new(),
            is_final: false,
            started_at_ms: now_ms,
        });
        if self.turns.len() > MAX_TURNS {
            let dropped = self.turns.remove(0);
            self.index.retain(|_, v| *v != dropped.id);
        }
        id
    }

    /// Non-empty turns in arrival order.
    pub fn snapshot(&self) -> Vec<CaptionTurn> {
        self.turns
            .iter()
            .filter(|t| !t.text.is_empty())
            .cloned()
            .collect()
    }

    /// The last `n` non-empty turns of both speakers, as `Interviewer: ...` lines.
    pub fn recent_text(&self, n: usize) -> String {
        let all = self.snapshot();
        let from = all.len().saturating_sub(n);
        all[from..]
            .iter()
            .map(|t| {
                let who = match t.speaker {
                    Speaker::Interviewer => "Interviewer",
                    Speaker::Candidate => "Candidate",
                };
                format!("{who}: {}", t.text)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn clear(&mut self) {
        self.turns.clear();
        self.index.clear();
    }
}

/// Merges the interviewer's final fragments into the last question.
#[derive(Debug, Default)]
pub struct QuestionAssembler {
    pending: Vec<CaptionTurn>,
    last_update_ms: u64,
}

impl QuestionAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed every caption update; only final interviewer turns with text are kept.
    pub fn accept(&mut self, turn: &CaptionTurn, now_ms: u64) {
        if turn.speaker == Speaker::Interviewer
            && turn.is_final
            && !turn.text.trim().is_empty()
            && !self.pending.iter().any(|t| t.id == turn.id)
        {
            self.pending.push(turn.clone());
            self.last_update_ms = now_ms;
        }
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Monotonic time at which `flush` will succeed, if anything is pending.
    pub fn ready_at_ms(&self) -> Option<u64> {
        self.has_pending()
            .then_some(self.last_update_ms + QUESTION_QUIET_MS)
    }

    /// The merged question once the speaker has been quiet for 700 ms.
    pub fn flush(&mut self, now_ms: u64) -> Option<String> {
        if !self.has_pending() || now_ms < self.last_update_ms + QUESTION_QUIET_MS {
            return None;
        }
        self.take()
    }

    /// The merged question right now (manual Answer), ignoring the quiet period.
    pub fn take(&mut self) -> Option<String> {
        if self.pending.is_empty() {
            return None;
        }
        self.pending.sort_by_key(|t| t.started_at_ms);
        let text = self
            .pending
            .iter()
            .map(|t| t.text.trim())
            .collect::<Vec<_>>()
            .join(" ");
        self.pending.clear();
        Some(text)
    }

    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// Cheap check used to gate auto-answer: a question mark or an opening cue word.
    pub fn looks_like_question(text: &str) -> bool {
        if text.contains('?') {
            return true;
        }
        const CUES: [&str; 21] = [
            "how",
            "what",
            "why",
            "when",
            "where",
            "which",
            "who",
            "tell",
            "describe",
            "explain",
            "walk",
            "design",
            "implement",
            "write",
            "can",
            "could",
            "would",
            "give",
            "suppose",
            "imagine",
            "let's",
        ];
        let lower = text.trim().to_lowercase();
        let first = lower
            .split(|c: char| !(c.is_alphanumeric() || c == '\''))
            .find(|w| !w.is_empty())
            .unwrap_or("");
        CUES.contains(&first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: &str = "en";

    fn partial(id: &str, t: &str) -> TranscriptionEvent {
        TranscriptionEvent::Partial {
            item_id: id.into(),
            text: t.into(),
        }
    }
    fn fin(id: &str, t: &str) -> TranscriptionEvent {
        TranscriptionEvent::Final {
            item_id: id.into(),
            text: t.into(),
        }
    }

    #[test]
    fn partial_then_final_share_a_stable_id() {
        let mut b = TranscriptBuffer::new();
        let a = b
            .accept(Speaker::Interviewer, &partial("i1", "Tell me"), 10, EN)
            .unwrap();
        let c = b
            .accept(
                Speaker::Interviewer,
                &partial("i1", "Tell me about"),
                20,
                EN,
            )
            .unwrap();
        let d = b
            .accept(
                Speaker::Interviewer,
                &fin("i1", "Tell me about yourself."),
                30,
                EN,
            )
            .unwrap();
        assert_eq!((a.id, c.id), (d.id, d.id));
        assert!(!a.is_final && d.is_final);
        assert_eq!(d.started_at_ms, 10);
        // Finished turns never change again.
        assert!(b
            .accept(Speaker::Interviewer, &partial("i1", "late"), 40, EN)
            .is_none());
        assert_eq!(b.snapshot().len(), 1);
    }

    /// Regression: an item that completes without deltas used to get its turn id only when its
    /// final arrived, i.e. after a newer item's partial, so it rendered below it.
    #[test]
    fn reserved_slot_keeps_item_order_when_the_older_item_finalizes_last() {
        let mut b = TranscriptBuffer::new();
        let s = Speaker::Interviewer;
        assert!(b.accept(s, &partial("a", ""), 1, EN).is_none()); // committed(a)
        assert!(b.accept(s, &partial("b", ""), 2, EN).is_none()); // committed(b)
        let pb = b.accept(s, &partial("b", "Please solve"), 3, EN).unwrap();
        let fa = b
            .accept(s, &fin("a", "What is the derivative"), 4, EN)
            .unwrap();
        assert!(fa.id < pb.id);
        let ids: Vec<_> = b.snapshot().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![fa.id, pb.id]);
    }

    #[test]
    fn same_item_id_for_two_speakers_is_two_turns() {
        let mut b = TranscriptBuffer::new();
        let a = b
            .accept(Speaker::Interviewer, &fin("x", "one"), 0, EN)
            .unwrap();
        let c = b
            .accept(Speaker::Candidate, &fin("x", "two"), 0, EN)
            .unwrap();
        assert_ne!(a.id, c.id);
    }

    #[test]
    fn ignores_non_text_events_and_empty_partials() {
        let mut b = TranscriptBuffer::new();
        assert!(b
            .accept(
                Speaker::Candidate,
                &TranscriptionEvent::Reconnecting { attempt: 1 },
                0,
                EN
            )
            .is_none());
        assert!(b
            .accept(Speaker::Candidate, &partial("a", "  "), 0, EN)
            .is_none());
        assert!(b.snapshot().is_empty());
    }

    #[test]
    fn caps_memory() {
        let mut b = TranscriptBuffer::new();
        for i in 0..400 {
            b.accept(Speaker::Interviewer, &fin(&format!("i{i}"), "x"), 0, EN);
        }
        assert_eq!(b.snapshot().len(), MAX_TURNS);
    }

    #[test]
    fn assembler_merges_fragments_after_quiet_period() {
        let mut b = TranscriptBuffer::new();
        let mut q = QuestionAssembler::new();
        let t1 = b
            .accept(Speaker::Interviewer, &fin("a", "Walk me through"), 100, EN)
            .unwrap();
        q.accept(&t1, 100);
        let t2 = b
            .accept(
                Speaker::Interviewer,
                &fin("b", "a project you led."),
                200,
                EN,
            )
            .unwrap();
        q.accept(&t2, 600);
        assert_eq!(
            q.flush(2000),
            None,
            "1.5 s has not passed since the last fragment"
        );
        assert_eq!(q.ready_at_ms(), Some(2100));
        assert_eq!(
            q.flush(2100).as_deref(),
            Some("Walk me through a project you led.")
        );
        assert_eq!(q.flush(5000), None);
    }

    #[test]
    fn split_sentence_is_one_question_for_a_manual_answer() {
        // A recogniser split at a 1.2 s pause: Answer pressed afterwards must see both halves.
        let mut b = TranscriptBuffer::new();
        let mut q = QuestionAssembler::new();
        let t1 = b
            .accept(
                Speaker::Interviewer,
                &fin("a", "Tell me about a time you disagreed"),
                0,
                EN,
            )
            .unwrap();
        q.accept(&t1, 1000);
        assert_eq!(q.flush(2000), None, "the quiet window has not elapsed");
        let t2 = b
            .accept(Speaker::Interviewer, &fin("b", "with your manager."), 0, EN)
            .unwrap();
        q.accept(&t2, 2200);
        assert_eq!(
            q.take().as_deref(),
            Some("Tell me about a time you disagreed with your manager.")
        );
    }

    #[test]
    fn noise_never_becomes_a_caption() {
        let mut b = TranscriptBuffer::new();
        assert!(b.accept(Speaker::Candidate, &fin("a", ""), 0, EN).is_none());
        assert!(b
            .accept(Speaker::Candidate, &fin("b", " . "), 0, EN)
            .is_none());
        assert!(b
            .accept(Speaker::Candidate, &fin("c", "말했다"), 0, EN)
            .is_none());
        assert!(b
            .accept(Speaker::Candidate, &partial("d", "와"), 0, EN)
            .is_none());
        assert!(b.snapshot().is_empty());
        // The same text is fine in its own language.
        assert!(b
            .accept(Speaker::Candidate, &fin("e", "말했다"), 0, "ko")
            .is_some());
        // A noise final closes a turn that already shows real text.
        b.accept(Speaker::Candidate, &partial("f", "Tell me"), 0, EN)
            .unwrap();
        let closed = b.accept(Speaker::Candidate, &fin("f", "."), 0, EN).unwrap();
        assert!(closed.is_final && closed.text == "Tell me");
    }

    #[test]
    fn assembler_ignores_candidate_and_partials() {
        let mut q = QuestionAssembler::new();
        let mut t = CaptionTurn {
            id: 0,
            speaker: Speaker::Candidate,
            text: "hi".into(),
            is_final: true,
            started_at_ms: 0,
        };
        q.accept(&t, 0);
        t.speaker = Speaker::Interviewer;
        t.is_final = false;
        q.accept(&t, 0);
        assert!(!q.has_pending());
    }

    #[test]
    fn question_heuristic() {
        assert!(QuestionAssembler::looks_like_question("Is that right?"));
        assert!(QuestionAssembler::looks_like_question(
            "  Describe a conflict you resolved"
        ));
        assert!(QuestionAssembler::looks_like_question(
            "Let's talk about caching"
        ));
        assert!(!QuestionAssembler::looks_like_question("Okay, thanks"));
        assert!(!QuestionAssembler::looks_like_question("Howard is here"));
    }
}
