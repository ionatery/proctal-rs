//! `Redacted<T>`: wraps text that must never reach logs (transcript, résumé, prompts,
//! answers, API keys). `Debug` and `Display` print the length only.

use std::fmt;

/// Something whose size can be reported without revealing its content.
pub trait RedactLen {
    fn redacted_len(&self) -> usize;
}

impl RedactLen for str {
    fn redacted_len(&self) -> usize {
        self.chars().count()
    }
}
impl RedactLen for String {
    fn redacted_len(&self) -> usize {
        self.as_str().redacted_len()
    }
}
impl<T: RedactLen + ?Sized> RedactLen for &T {
    fn redacted_len(&self) -> usize {
        (**self).redacted_len()
    }
}
impl<T: RedactLen> RedactLen for Option<T> {
    fn redacted_len(&self) -> usize {
        self.as_ref().map_or(0, RedactLen::redacted_len)
    }
}
impl<T: RedactLen> RedactLen for Vec<T> {
    fn redacted_len(&self) -> usize {
        self.iter().map(RedactLen::redacted_len).sum()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Redacted<T>(T);

impl<T> Redacted<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }
    /// Deliberately named: every call site that reads the secret value is greppable.
    pub fn expose(&self) -> &T {
        &self.0
    }
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T: RedactLen> fmt::Debug for Redacted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<redacted {} chars>", self.0.redacted_len())
    }
}
impl<T: RedactLen> fmt::Display for Redacted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_length_only() {
        let r = Redacted::new("sk-secret".to_string());
        assert_eq!(format!("{r}"), "<redacted 9 chars>");
        assert_eq!(format!("{r:?}"), "<redacted 9 chars>");
        assert!(!format!("{r:#?}").contains("secret"));
    }

    #[test]
    fn counts_chars_not_bytes() {
        assert_eq!(Redacted::new("héllo").to_string(), "<redacted 5 chars>");
    }

    #[test]
    fn works_for_containers_and_nested_in_derive_debug() {
        #[derive(Debug)]
        #[allow(dead_code)]
        struct Holder {
            key: Redacted<String>,
            lines: Redacted<Vec<String>>,
        }
        let h = Holder {
            key: Redacted::new("abc".into()),
            lines: Redacted::new(vec!["ab".into(), "cde".into()]),
        };
        let s = format!("{h:?}");
        assert!(s.contains("<redacted 3 chars>") && s.contains("<redacted 5 chars>"));
        assert_eq!(h.key.expose(), "abc");
    }
}
