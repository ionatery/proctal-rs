//! Fast vs deep routing.
//!
//! The C# reference exposes "deep" as an explicit one-shot action (xhigh reasoning on
//! a separate deployment) while fast answers use `reasoning: none`. Here the engine
//! decides: the fast model answers by default with the user's own reasoning setting;
//! the deep model is used when `deep_model` is configured and the question warrants it
//! (images, long or multi-part prompts, coding / design / algorithm questions).

use crate::{AppPreferences, ProctalError, Reasoning, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteKind {
    Fast,
    Deep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub kind: RouteKind,
    pub model: String,
    pub reasoning: Reasoning,
}

const DEEP_WORDS: [&str; 22] = [
    "design", "architect", "implement", "algorithm", "complexity", "optimi", "debug", "refactor",
    "write a", "write the", "code", "function", "sql", "query", "leetcode", "scalab", "trade-off",
    "tradeoff", "distributed", "concurren", "data structure", "system",
];

const LONG_QUESTION_WORDS: usize = 60;

/// Whether `question` is hard enough to justify the deep model.
pub fn warrants_deep(question: &str, has_images: bool) -> bool {
    if has_images {
        return true;
    }
    if question.split_whitespace().count() > LONG_QUESTION_WORDS || question.contains("```") {
        return true;
    }
    let lower = question.to_lowercase();
    DEEP_WORDS.iter().any(|w| lower.contains(w))
}

/// Picks the model and reasoning effort for a live answer.
pub fn route(prefs: &AppPreferences, question: &str, has_images: bool) -> Result<Route> {
    let fast = prefs.answer_model.trim();
    let deep = prefs.deep_model.trim();
    if fast.is_empty() && deep.is_empty() {
        return Err(ProctalError::NotConfigured);
    }
    if !deep.is_empty() && (fast.is_empty() || warrants_deep(question, has_images)) {
        return Ok(Route {
            kind: RouteKind::Deep,
            model: deep.to_string(),
            reasoning: prefs.reasoning.max_with(Reasoning::High),
        });
    }
    Ok(Route { kind: RouteKind::Fast, model: fast.to_string(), reasoning: prefs.reasoning })
}

trait MaxWith {
    fn max_with(self, other: Self) -> Self;
}

impl MaxWith for Reasoning {
    fn max_with(self, other: Self) -> Self {
        fn rank(r: Reasoning) -> u8 {
            match r {
                Reasoning::None => 0,
                Reasoning::Low => 1,
                Reasoning::Medium => 2,
                Reasoning::High => 3,
            }
        }
        if rank(self) >= rank(other) {
            self
        } else {
            other
        }
    }
}

/// Model for practice question generation and scoring: the deep model when set.
pub fn practice_model(prefs: &AppPreferences) -> Result<String> {
    let deep = prefs.deep_model.trim();
    let fast = prefs.answer_model.trim();
    let m = if deep.is_empty() { fast } else { deep };
    if m.is_empty() {
        Err(ProctalError::NotConfigured)
    } else {
        Ok(m.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs(fast: &str, deep: &str) -> AppPreferences {
        AppPreferences { answer_model: fast.into(), deep_model: deep.into(), ..AppPreferences::default() }
    }

    // Ported: FastModeTests (fast path uses the fast deployment with reasoning none) and
    // DeepAnswerTests (deep uses a separate deployment and does not alter saved settings).
    #[test]
    fn behavioural_questions_stay_on_the_fast_model() {
        let p = prefs("fast", "deep");
        let r = route(&p, "Tell me about a time you disagreed with your manager.", false).unwrap();
        assert_eq!(r, Route { kind: RouteKind::Fast, model: "fast".into(), reasoning: Reasoning::None });
    }

    #[test]
    fn hard_questions_use_the_deep_model_with_high_reasoning() {
        let p = prefs("fast", "deep");
        for q in ["Design a rate limiter for an API gateway", "Write a function that finds two sum", "Explain time complexity of quicksort"] {
            let r = route(&p, q, false).unwrap();
            assert_eq!((r.kind, r.model.as_str(), r.reasoning), (RouteKind::Deep, "deep", Reasoning::High), "{q}");
        }
        assert_eq!(p.reasoning, Reasoning::None, "routing never mutates preferences");
    }

    #[test]
    fn images_and_long_questions_warrant_deep() {
        let p = prefs("fast", "deep");
        assert_eq!(route(&p, "What is this?", true).unwrap().kind, RouteKind::Deep);
        let long = "word ".repeat(80);
        assert_eq!(route(&p, &long, false).unwrap().kind, RouteKind::Deep);
    }

    #[test]
    fn without_a_deep_model_everything_is_fast() {
        let p = prefs("fast", "");
        let r = route(&p, "Design a distributed cache", true).unwrap();
        assert_eq!((r.kind, r.model.as_str()), (RouteKind::Fast, "fast"));
    }

    #[test]
    fn only_deep_configured_still_answers_and_user_reasoning_is_kept_when_higher() {
        let p = AppPreferences { reasoning: Reasoning::High, ..prefs("", "deep") };
        let r = route(&p, "hello?", false).unwrap();
        assert_eq!((r.kind, r.reasoning), (RouteKind::Deep, Reasoning::High));
        let p = AppPreferences { reasoning: Reasoning::Medium, ..prefs("fast", "") };
        assert_eq!(route(&p, "hi?", false).unwrap().reasoning, Reasoning::Medium);
    }

    #[test]
    fn nothing_configured_is_not_configured() {
        assert_eq!(route(&prefs("", " "), "x", false), Err(ProctalError::NotConfigured));
        assert_eq!(practice_model(&prefs("a", "b")).unwrap(), "b");
        assert_eq!(practice_model(&prefs("a", "")).unwrap(), "a");
        assert!(practice_model(&prefs("", "")).is_err());
    }
}
