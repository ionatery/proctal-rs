//! Rolling conversation context sent with every answer request.
//!
//! Ported rules from `ConversationContextTests.cs`: the latest completed exchange is
//! kept (almost) whole, older exchanges stay available but are bounded with a visible
//! "trimmed" marker, only completed answers enter the context, and the current
//! question is never part of its own history.

use crate::{ChatMessage, Role};

/// Exchanges remembered per session.
const MAX_EXCHANGES: usize = 12;
/// The latest exchange is kept this long per side (chars) before middle-trimming.
const LATEST_LIMIT: usize = 60_000;
/// Older exchanges are bounded per side.
const OLDER_QUESTION_LIMIT: usize = 1_500;
const OLDER_ANSWER_LIMIT: usize = 3_000;
/// Total for older exchanges.
const OLDER_TOTAL_LIMIT: usize = 12_000;

pub const TRIM_MARKER: &str = "\n[... trimmed ...]\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchange {
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Default, Clone)]
pub struct Conversation {
    exchanges: Vec<Exchange>,
}

/// Keeps the head and the tail of `text` within `max` chars, marking the cut.
pub fn trim_middle(text: &str, max: usize) -> String {
    let len = text.chars().count();
    if len <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(TRIM_MARKER.chars().count()).max(2);
    let head = keep / 2;
    let tail = keep - head;
    let head_s: String = text.chars().take(head).collect();
    let tail_s: String = text.chars().skip(len - tail).collect();
    format!("{head_s}{TRIM_MARKER}{tail_s}")
}

impl Conversation {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a *completed* exchange. Failed or cancelled answers must not be pushed.
    pub fn push(&mut self, question: impl Into<String>, answer: impl Into<String>) {
        self.exchanges.push(Exchange {
            question: question.into(),
            answer: answer.into(),
        });
        if self.exchanges.len() > MAX_EXCHANGES {
            self.exchanges.remove(0);
        }
    }

    #[cfg(test)]
    pub fn clear(&mut self) {
        self.exchanges.clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.exchanges.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.exchanges.is_empty()
    }

    #[cfg(test)]
    pub fn last(&self) -> Option<&Exchange> {
        self.exchanges.last()
    }

    /// History as alternating user/assistant messages, oldest first.
    pub fn messages(&self) -> Vec<ChatMessage> {
        let n = self.exchanges.len();
        let mut older_budget = OLDER_TOTAL_LIMIT;
        let mut out: Vec<Exchange> = Vec::with_capacity(n);
        // Newest first so the budget favours recent exchanges.
        for (i, ex) in self.exchanges.iter().enumerate().rev() {
            if i + 1 == n {
                out.push(Exchange {
                    question: trim_middle(&ex.question, LATEST_LIMIT),
                    answer: trim_middle(&ex.answer, LATEST_LIMIT),
                });
                continue;
            }
            let q = trim_middle(&ex.question, OLDER_QUESTION_LIMIT.min(older_budget));
            older_budget = older_budget.saturating_sub(q.chars().count());
            let a = trim_middle(&ex.answer, OLDER_ANSWER_LIMIT.min(older_budget));
            older_budget = older_budget.saturating_sub(a.chars().count());
            out.push(Exchange {
                question: q,
                answer: a,
            });
            if older_budget < 100 {
                break;
            }
        }
        out.reverse();
        out.into_iter()
            .flat_map(|e| {
                [
                    ChatMessage {
                        role: Role::User,
                        text: e.question,
                    },
                    ChatMessage {
                        role: Role::Assistant,
                        text: e.answer,
                    },
                ]
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(c: &Conversation) -> String {
        c.messages()
            .into_iter()
            .map(|m| m.text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    // Ported: FollowOnAnswerReceivesEarlierQuestionAndAnswerWithoutCurrentEntry.
    #[test]
    fn follow_on_sees_earlier_exchange_not_current_question() {
        let mut c = Conversation::new();
        c.push(
            "Design a customer lookup",
            "Use a dictionary keyed by customer ID.",
        );
        let text = joined(&c);
        assert!(text.contains("Design a customer lookup"));
        assert!(text.contains("keyed by customer ID"));
        assert!(!text.contains("What about duplicates?"));
    }

    // Ported: LatestCompleteAnswerKeepsCodeAndTheFullQuestion.
    #[test]
    fn latest_pair_is_kept_complete() {
        let mut c = Conversation::new();
        let q = format!("QUESTION_START{}QUESTION_END", "q".repeat(2400));
        let a = format!(
            "ANSWER_START{}\n```python\ndef crucial_loop():\n    return 42\n```\n{}ANSWER_END",
            "x".repeat(6000),
            "y".repeat(6000)
        );
        c.push(q.clone(), a.clone());
        let m = c.messages();
        assert_eq!(m[0].text, q);
        assert_eq!(m[1].text, a);
    }

    // Ported: EarlierSessionExchangesStayAvailableAfterThreeNewAnswers.
    #[test]
    fn earlier_exchanges_stay_in_order() {
        let mut c = Conversation::new();
        for i in 1..=5 {
            c.push(format!("QUESTION_{i}"), format!("ANSWER_{i}"));
        }
        let text = joined(&c);
        for i in 1..=5 {
            assert!(
                text.contains(&format!("QUESTION_{i}")) && text.contains(&format!("ANSWER_{i}"))
            );
        }
        assert!(text.find("QUESTION_3").unwrap() < text.find("QUESTION_4").unwrap());
        assert!(text.find("QUESTION_4").unwrap() < text.find("QUESTION_5").unwrap());
    }

    // Ported: OlderContextIsBoundedWhileTheLatestPairRemainsComplete.
    #[test]
    fn older_context_is_bounded_latest_stays_whole() {
        let mut c = Conversation::new();
        for i in 0..3 {
            c.push(
                format!("QUESTION_START_{i}{}QUESTION_END_{i}", "q".repeat(4000)),
                format!("ANSWER_START_{i}{}ANSWER_END_{i}", "x".repeat(10_000)),
            );
        }
        let m = c.messages();
        let text = joined(&c);
        assert!(text.chars().count() <= 28_000, "{}", text.chars().count());
        assert!(m[5]
            .text
            .contains(&format!("ANSWER_START_2{}ANSWER_END_2", "x".repeat(10_000))));
        for i in 0..3 {
            for marker in [
                "QUESTION_START_",
                "QUESTION_END_",
                "ANSWER_START_",
                "ANSWER_END_",
            ] {
                assert!(text.contains(&format!("{marker}{i}")), "{marker}{i}");
            }
        }
        assert!(text.contains("trimmed"));
    }

    // Ported: VeryLargeSessionReferencesHaveALabelledInputBudget.
    #[test]
    fn huge_answers_are_trimmed_with_a_label() {
        let mut c = Conversation::new();
        c.push("Huge answer", format!("{}ANSWER_END", "x".repeat(200_000)));
        let text = joined(&c);
        assert!(text.chars().count() < 160_000);
        assert!(text.contains("trimmed") && text.contains("ANSWER_END"));
    }

    #[test]
    fn caps_exchange_count() {
        let mut c = Conversation::new();
        for i in 0..30 {
            c.push(format!("q{i}"), format!("a{i}"));
        }
        assert_eq!(c.len(), MAX_EXCHANGES);
        assert_eq!(c.last().unwrap().question, "q29");
    }
}
