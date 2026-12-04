//! Incremental Server-Sent Events parser: bytes in, events out.
//! Follows the WHATWG EventSource processing rules (LF, CR and CRLF line ends,
//! multi-line `data:`, `:` comments). Chunks may split anywhere, including inside
//! a UTF-8 sequence, because lines are decoded only once complete.

/// Longest line and longest accumulated `data` accepted before the parser gives up
/// (a server that never sends a newline must not grow memory without bound).
pub const MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}

#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    /// Previous byte was CR, so an immediately following LF belongs to it.
    skip_lf: bool,
    event: Option<String>,
    id: Option<String>,
    data: String,
    has_data: bool,
    overflowed: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// True once a line or event exceeded [`MAX_BYTES`]; the parser then ignores all input.
    pub fn overflowed(&self) -> bool {
        self.overflowed
    }

    /// Feed the next chunk; returns every event completed by it.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut out = Vec::new();
        for &b in chunk {
            if self.overflowed {
                break;
            }
            if std::mem::take(&mut self.skip_lf) && b == b'\n' {
                continue;
            }
            match b {
                b'\n' => self.end_line(&mut out),
                b'\r' => {
                    self.skip_lf = true;
                    self.end_line(&mut out);
                }
                _ if self.line.len() >= MAX_BYTES => self.overflowed = true,
                _ => self.line.push(b),
            }
        }
        out
    }

    fn end_line(&mut self, out: &mut Vec<SseEvent>) {
        let bytes = std::mem::take(&mut self.line);
        let line = String::from_utf8_lossy(&bytes);
        if line.is_empty() {
            // Blank line dispatches. An event with no `data:` line is dropped.
            let event = self.event.take();
            let id = self.id.take();
            if std::mem::take(&mut self.has_data) {
                out.push(SseEvent {
                    event,
                    data: std::mem::take(&mut self.data),
                    id,
                });
            }
            self.data.clear();
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (&*line, ""),
        };
        match field {
            "data" => {
                if self.data.len() + value.len() >= MAX_BYTES {
                    self.overflowed = true;
                    return;
                }
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            "event" => self.event = Some(value.to_owned()),
            "id" if !value.contains('\0') => self.id = Some(value.to_owned()),
            _ => {} // retry and unknown fields are ignored
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(input: &[u8]) -> Vec<SseEvent> {
        SseParser::new().push(input)
    }

    fn ev(event: Option<&str>, data: &str) -> SseEvent {
        SseEvent {
            event: event.map(Into::into),
            data: data.into(),
            id: None,
        }
    }

    #[test]
    fn basic_event_with_type() {
        assert_eq!(
            all(b"event: x\ndata: hello\n\n"),
            vec![ev(Some("x"), "hello")]
        );
    }

    #[test]
    fn crlf_cr_and_lf_are_equivalent() {
        let want = vec![ev(None, "a"), ev(None, "b")];
        assert_eq!(all(b"data: a\r\n\r\ndata: b\r\n\r\n"), want);
        assert_eq!(all(b"data: a\n\ndata: b\n\n"), want);
        assert_eq!(all(b"data: a\r\rdata: b\r\r"), want);
    }

    #[test]
    fn multi_line_data_joins_with_newline() {
        assert_eq!(
            all(b"data: a\ndata: b\ndata:\ndata: c\n\n"),
            vec![ev(None, "a\nb\n\nc")]
        );
    }

    #[test]
    fn comments_and_unknown_fields_ignored() {
        assert_eq!(
            all(b": keep-alive\nretry: 5\nfoo: bar\ndata: x\n\n"),
            vec![ev(None, "x")]
        );
    }

    #[test]
    fn only_one_leading_space_stripped_and_no_space_ok() {
        assert_eq!(
            all(b"data:  two\n\ndata:none\n\n"),
            vec![ev(None, " two"), ev(None, "none")]
        );
    }

    #[test]
    fn empty_data_dispatches_but_no_data_does_not() {
        assert_eq!(all(b"data:\n\n"), vec![ev(None, "")]);
        assert!(all(b"event: only\n\n").is_empty());
        // The event name must not leak into the next event.
        assert_eq!(all(b"event: only\n\ndata: x\n\n"), vec![ev(None, "x")]);
    }

    #[test]
    fn id_is_captured() {
        let e = all(b"id: 7\ndata: x\n\n");
        assert_eq!(e[0].id.as_deref(), Some("7"));
    }

    #[test]
    fn incomplete_event_is_not_emitted() {
        assert!(all(b"data: partial\n").is_empty());
    }

    #[test]
    fn field_without_colon_is_field_with_empty_value() {
        assert_eq!(all(b"data\n\n"), vec![ev(None, "")]);
    }

    #[test]
    fn split_at_every_byte_matches_whole() {
        let input = "event: a\r\ndata: héllo 🦀\r\ndata: second\r\n\r\n: c\r\ndata: x\n\ndata: y\r\rdata: z\r\n\r\n".as_bytes();
        let whole = all(input);
        assert_eq!(whole.len(), 4);
        assert_eq!(whole[0].data, "héllo 🦀\nsecond");
        for split in 0..=input.len() {
            let mut p = SseParser::new();
            let mut got = p.push(&input[..split]);
            got.extend(p.push(&input[split..]));
            assert_eq!(got, whole, "split at {split}");
        }
    }

    #[test]
    fn one_byte_at_a_time_matches_whole() {
        let input = "data: ñ🦀\r\n\r\ndata: b\n\n".as_bytes();
        let mut p = SseParser::new();
        let got: Vec<_> = input.iter().flat_map(|b| p.push(&[*b])).collect();
        assert_eq!(got, all(input));
    }

    #[test]
    fn crlf_split_between_cr_and_lf_is_one_line_end() {
        let mut p = SseParser::new();
        let mut got = p.push(b"data: a\r");
        got.extend(p.push(b"\n\r"));
        got.extend(p.push(b"\n"));
        assert_eq!(got, vec![ev(None, "a")]);
    }

    #[test]
    fn oversized_line_or_event_stops_the_parser() {
        let mut p = SseParser::new();
        assert!(p.push(&vec![b'x'; MAX_BYTES + 1]).is_empty());
        assert!(p.overflowed());
        assert!(
            p.push(
                b"data: ok

"
            )
            .is_empty(),
            "ignores input after overflow"
        );

        let mut p = SseParser::new();
        let line = format!(
            "data: {}
",
            "y".repeat(MAX_BYTES / 2)
        );
        p.push(line.as_bytes());
        assert!(!p.overflowed());
        p.push(line.as_bytes());
        assert!(p.overflowed());
    }

    #[test]
    fn invalid_utf8_is_lossy_not_a_panic() {
        let e = all(b"data: \xff\n\n");
        assert_eq!(e[0].data, "\u{fffd}");
    }
}
