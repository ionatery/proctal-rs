//! OpenAI Responses API streaming (Azure OpenAI v1 and api.openai.com).
//! Wire structs are hand-written with serde; SSE parsing is `crate::sse`.

use std::collections::VecDeque;

use base64::Engine as _;
use bytes::Bytes;
use futures::stream::{self, BoxStream, StreamExt};
use reqwest::header::{HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};
use url::Url;

use crate::sse::SseParser;
use crate::{
    AnswerEvent, AnswerProvider, AnswerRequest, ProctalError, ProviderKind, Reasoning, Redacted,
    Result, Role, Usage,
};

/// The Responses API caps a request at 50 images.
pub const MAX_INPUT_IMAGES: usize = 50;

// ---------------------------------------------------------------------------
// Wire: request
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct WireRequest<'a> {
    model: &'a str,
    instructions: &'a str,
    input: Vec<WireMessage<'a>>,
    reasoning: WireReasoning,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<WireText<'a>>,
    stream: bool,
    store: bool,
}

#[derive(Serialize)]
struct WireReasoning {
    effort: &'static str,
}

#[derive(Serialize)]
struct WireText<'a> {
    format: WireFormat<'a>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum WireFormat<'a> {
    JsonSchema { name: &'static str, schema: &'a serde_json::Value, strict: bool },
}

#[derive(Serialize)]
struct WireMessage<'a> {
    role: &'static str,
    content: WireContent<'a>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum WireContent<'a> {
    Text(&'a str),
    Parts(Vec<WirePart<'a>>),
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum WirePart<'a> {
    InputText { text: &'a str },
    InputImage { image_url: String, detail: &'static str },
}

fn effort(r: Reasoning) -> &'static str {
    match r {
        Reasoning::None => "none",
        Reasoning::Low => "low",
        Reasoning::Medium => "medium",
        Reasoning::High => "high",
    }
}

fn build_body(req: &AnswerRequest) -> Result<Vec<u8>> {
    if req.images.len() > MAX_INPUT_IMAGES {
        return Err(ProctalError::Unsupported(format!("more than {MAX_INPUT_IMAGES} images")));
    }
    let engine = base64::engine::general_purpose::STANDARD;
    let image_parts = || {
        req.images.iter().map(|a| WirePart::InputImage {
            image_url: format!("data:image/jpeg;base64,{}", engine.encode(&a.jpeg)),
            detail: "auto",
        })
    };
    let last_user = req.messages.iter().rposition(|m| m.role == Role::User);
    let mut input: Vec<WireMessage> = req
        .messages
        .iter()
        .enumerate()
        .map(|(i, m)| WireMessage {
            role: match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            },
            content: if Some(i) == last_user && !req.images.is_empty() {
                let mut parts = vec![WirePart::InputText { text: &m.text }];
                parts.extend(image_parts());
                WireContent::Parts(parts)
            } else {
                WireContent::Text(&m.text)
            },
        })
        .collect();
    if last_user.is_none() && !req.images.is_empty() {
        input.push(WireMessage { role: "user", content: WireContent::Parts(image_parts().collect()) });
    }
    let body = WireRequest {
        model: &req.model,
        instructions: &req.instructions,
        input,
        reasoning: WireReasoning { effort: effort(req.reasoning) },
        text: req.json_schema.as_ref().map(|schema| WireText {
            format: WireFormat::JsonSchema { name: "response", schema, strict: true },
        }),
        stream: true,
        store: false,
    };
    serde_json::to_vec(&body).map_err(|e| ProctalError::Unsupported(format!("request encoding: {e}")))
}

// ---------------------------------------------------------------------------
// Wire: events
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct WireEvent {
    #[serde(rename = "type", default)]
    kind: String,
    delta: Option<String>,
    response: Option<WireResponse>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct WireResponse {
    service_tier: Option<String>,
    usage: Option<WireUsage>,
    error: Option<WireError>,
    incomplete_details: Option<WireIncomplete>,
    #[serde(default)]
    output: Vec<WireOutputItem>,
}

#[derive(Deserialize)]
struct WireUsage {
    #[serde(default)]
    input_tokens: u32,
    #[serde(default)]
    output_tokens: u32,
}

#[derive(Deserialize)]
struct WireError {
    message: Option<String>,
}

#[derive(Deserialize)]
struct WireIncomplete {
    reason: Option<String>,
}

#[derive(Deserialize)]
struct WireOutputItem {
    #[serde(default)]
    content: Vec<WireOutputPart>,
}

#[derive(Deserialize)]
struct WireOutputPart {
    text: Option<String>,
}

/// Turns SSE `data:` payloads into answer events.
#[derive(Default)]
struct Decoder {
    emitted: bool,
    complete: bool,
}

impl Decoder {
    fn decode(&mut self, data: &str) -> Vec<Result<AnswerEvent>> {
        if data == "[DONE]" {
            return Vec::new();
        }
        let ev: WireEvent = match serde_json::from_str(data) {
            Ok(e) => e,
            Err(e) => {
                self.complete = true;
                return vec![Err(ProctalError::Network(format!("unreadable stream event: {e}")))];
            }
        };
        match ev.kind.as_str() {
            "response.output_text.delta" | "response.refusal.delta" => match ev.delta {
                Some(d) if !d.is_empty() => {
                    self.emitted = true;
                    vec![Ok(AnswerEvent::Delta(d))]
                }
                _ => Vec::new(),
            },
            "response.completed" => {
                self.complete = true;
                let mut out = Vec::new();
                let resp = ev.response;
                if !self.emitted {
                    // Some gateways send only the final object; recover its text.
                    let text: String = resp
                        .iter()
                        .flat_map(|r| &r.output)
                        .flat_map(|i| &i.content)
                        .filter_map(|p| p.text.as_deref())
                        .collect();
                    if !text.is_empty() {
                        out.push(Ok(AnswerEvent::Delta(text)));
                    }
                }
                let (usage, tier) = match resp {
                    Some(r) => (
                        r.usage.map(|u| Usage { input_tokens: u.input_tokens, output_tokens: u.output_tokens }),
                        r.service_tier,
                    ),
                    None => (None, None),
                };
                out.push(Ok(AnswerEvent::Done { usage, tier }));
                out
            }
            "response.failed" | "response.incomplete" | "error" => {
                self.complete = true;
                let resp = ev.response;
                let message = resp
                    .as_ref()
                    .and_then(|r| r.error.as_ref().and_then(|e| e.message.clone()))
                    .or_else(|| {
                        resp.as_ref()
                            .and_then(|r| r.incomplete_details.as_ref())
                            .and_then(|d| d.reason.as_ref())
                            .map(|r| format!("the answer was cut short ({r})"))
                    })
                    .or(ev.message)
                    .unwrap_or_else(|| "The provider did not complete this answer.".into());
                vec![Err(ProctalError::Provider { status: 200, message })]
            }
            _ => Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Provider
// ---------------------------------------------------------------------------

pub struct ResponsesProvider {
    client: reqwest::Client,
    url: Url,
    kind: ProviderKind,
    key: Redacted<String>,
}

impl ResponsesProvider {
    /// `endpoint` must already have passed `endpoint::validate_endpoint`; `client` should
    /// come from `providers::secure_http_client` (no redirects).
    pub fn new(client: reqwest::Client, kind: ProviderKind, endpoint: &Url, key: Redacted<String>) -> Self {
        Self { client, url: responses_url(endpoint, kind), kind, key }
    }

    fn request(&self, body: Vec<u8>) -> Result<reqwest::RequestBuilder> {
        let key = self.key.expose();
        let (name, value) = match self.kind {
            ProviderKind::Azure => (HeaderName::from_static("api-key"), key.clone()),
            ProviderKind::OpenAi => (AUTHORIZATION, format!("Bearer {key}")),
        };
        let mut value = HeaderValue::from_str(&value)
            .map_err(|_| ProctalError::Network("the API key contains invalid characters".into()))?;
        value.set_sensitive(true);
        Ok(self
            .client
            .post(self.url.clone())
            .header(name, value)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "text/event-stream")
            .body(body))
    }
}

/// `https://x.openai.azure.com` -> `.../openai/v1/responses`; `https://api.openai.com`
/// -> `.../v1/responses`; an explicit `/v1` (or `/openai/v1`) path is respected.
fn responses_url(endpoint: &Url, kind: ProviderKind) -> Url {
    let mut url = endpoint.clone();
    let path = endpoint.path().trim_end_matches('/');
    let new = match (path, kind) {
        ("", ProviderKind::Azure) | ("/openai", _) => "/openai/v1/responses".to_owned(),
        ("", ProviderKind::OpenAi) => "/v1/responses".to_owned(),
        (p, _) => format!("{p}/responses"),
    };
    url.set_path(&new);
    url
}

enum Phase {
    Start(Box<reqwest::RequestBuilder>),
    Body(BoxStream<'static, reqwest::Result<Bytes>>),
    Finished,
}

struct Run {
    phase: Phase,
    parser: SseParser,
    decoder: Decoder,
    pending: VecDeque<Result<AnswerEvent>>,
    cancel: CancellationToken,
}

/// reqwest's top-level message ("error sending request") hides the useful part, so append
/// the deepest source (e.g. DNS failure, TLS error, connection refused). URL is stripped.
fn net_err(e: reqwest::Error) -> ProctalError {
    let e = e.without_url();
    let mut msg = e.to_string();
    let mut src = std::error::Error::source(&e);
    let mut root = None;
    while let Some(s) = src {
        root = Some(s.to_string());
        src = s.source();
    }
    if let Some(r) = root.filter(|r| !r.is_empty() && !msg.contains(r.as_str())) {
        msg = format!("{msg} ({r})");
    }
    ProctalError::Network(msg)
}

/// Extracts `error.message` from a JSON error body, else a trimmed excerpt.
fn error_message(body: &str) -> String {
    #[derive(Deserialize)]
    struct Outer {
        error: Option<WireError>,
        message: Option<String>,
    }
    serde_json::from_str::<Outer>(body)
        .ok()
        .and_then(|o| o.error.and_then(|e| e.message).or(o.message))
        .unwrap_or_else(|| body.chars().take(300).collect())
}

impl Run {
    async fn next(&mut self) -> Option<Result<AnswerEvent>> {
        loop {
            if let Some(item) = self.pending.pop_front() {
                return Some(item);
            }
            match std::mem::replace(&mut self.phase, Phase::Finished) {
                Phase::Finished => return None,
                Phase::Start(builder) => {
                    let sent = tokio::select! {
                        biased;
                        _ = self.cancel.cancelled() => return Some(Err(ProctalError::Cancelled)),
                        r = builder.send() => r,
                    };
                    let resp = match sent {
                        Ok(r) => r,
                        Err(e) => return Some(Err(net_err(e))),
                    };
                    let status = resp.status();
                    debug!(status = status.as_u16(), "responses stream opened");
                    if !status.is_success() {
                        let body = resp.text().await.unwrap_or_default();
                        return Some(Err(ProctalError::Provider {
                            status: status.as_u16(),
                            message: error_message(&body),
                        }));
                    }
                    self.phase = Phase::Body(resp.bytes_stream().boxed());
                }
                Phase::Body(mut body) => {
                    let chunk = tokio::select! {
                        biased;
                        _ = self.cancel.cancelled() => return Some(Err(ProctalError::Cancelled)),
                        c = body.next() => c,
                    };
                    match chunk {
                        None => {
                            return Some(Err(ProctalError::Network(
                                "the answer stream ended early".into(),
                            )))
                        }
                        Some(Err(e)) => return Some(Err(net_err(e))),
                        Some(Ok(bytes)) => {
                            for event in self.parser.push(&bytes) {
                                self.pending.extend(self.decoder.decode(&event.data));
                                if self.decoder.complete {
                                    break;
                                }
                            }
                            if !self.decoder.complete {
                                self.phase = Phase::Body(body);
                            }
                        }
                    }
                }
            }
        }
    }
}

impl AnswerProvider for ResponsesProvider {
    fn stream(
        &self,
        req: AnswerRequest,
        cancel: CancellationToken,
    ) -> BoxStream<'static, Result<AnswerEvent>> {
        debug!(
            model = %req.model,
            messages = req.messages.len(),
            images = req.images.len(),
            structured = req.json_schema.is_some(),
            instructions = %Redacted::new(req.instructions.as_str()),
            "responses request"
        );
        let builder = build_body(&req).and_then(|b| self.request(b));
        let phase = match builder {
            Ok(b) => Phase::Start(Box::new(b)),
            Err(e) => {
                warn!(error = %e, "could not build request");
                return stream::once(async move { Err(e) }).boxed();
            }
        };
        let run = Run {
            phase,
            parser: SseParser::new(),
            decoder: Decoder::default(),
            pending: VecDeque::new(),
            cancel,
        };
        stream::unfold(run, |mut run| async move { run.next().await.map(|item| (item, run)) }).boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attachment, ChatMessage};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const TEXT: &str = include_str!("../../tests/fixtures/responses_text.sse");
    const FAILED: &str = include_str!("../../tests/fixtures/responses_failed.sse");
    const COMPLETED_ONLY: &str = include_str!("../../tests/fixtures/responses_completed_only.sse");

    fn decode_all(fixture: &str, chunk: usize) -> Vec<Result<AnswerEvent>> {
        let mut p = SseParser::new();
        let mut d = Decoder::default();
        let mut out = Vec::new();
        for c in fixture.as_bytes().chunks(chunk) {
            for e in p.push(c) {
                out.extend(d.decode(&e.data));
            }
        }
        out
    }

    fn request(msgs: Vec<ChatMessage>) -> AnswerRequest {
        AnswerRequest {
            model: "gpt-x".into(),
            reasoning: Reasoning::Low,
            instructions: "be brief".into(),
            messages: msgs,
            images: vec![],
            json_schema: None,
        }
    }

    fn user(t: &str) -> ChatMessage {
        ChatMessage { role: Role::User, text: t.into() }
    }

    #[test]
    fn text_fixture_decodes_at_any_chunking() {
        let want = vec![
            Ok(AnswerEvent::Delta("Hello".into())),
            Ok(AnswerEvent::Delta(", wörld 🦀".into())),
            Ok(AnswerEvent::Done {
                usage: Some(Usage { input_tokens: 12, output_tokens: 5 }),
                tier: Some("priority".into()),
            }),
        ];
        for chunk in [1, 2, 3, 7, 64, 100_000] {
            assert_eq!(decode_all(TEXT, chunk), want, "chunk size {chunk}");
        }
    }

    #[test]
    fn failed_fixture_yields_delta_then_provider_error() {
        let got = decode_all(FAILED, 5);
        assert_eq!(got[0], Ok(AnswerEvent::Delta("partial".into())));
        assert_eq!(
            got[1],
            Err(ProctalError::Provider { status: 200, message: "The model is overloaded.".into() })
        );
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn completed_only_recovers_text_from_final_object() {
        let got = decode_all(COMPLETED_ONLY, 1000);
        assert_eq!(got[0], Ok(AnswerEvent::Delta("{\"ok\":true}".into())));
        assert_eq!(
            got[1],
            Ok(AnswerEvent::Done { usage: Some(Usage { input_tokens: 3, output_tokens: 4 }), tier: None })
        );
    }

    #[test]
    fn malformed_event_is_a_network_error() {
        let got = Decoder::default().decode("{not json");
        assert!(matches!(got[0], Err(ProctalError::Network(_))));
    }

    #[test]
    fn body_has_expected_shape() {
        let mut req = request(vec![user("q1"), ChatMessage { role: Role::Assistant, text: "a1".into() }, user("q2")]);
        req.images = vec![Attachment {
            id: uuid::Uuid::nil(),
            jpeg: Bytes::from_static(b"\xff\xd8"),
            width: 1,
            height: 1,
        }];
        req.json_schema = Some(serde_json::json!({"type":"object"}));
        let v: serde_json::Value = serde_json::from_slice(&build_body(&req).unwrap()).unwrap();
        assert_eq!(v["model"], "gpt-x");
        assert_eq!(v["stream"], true);
        assert_eq!(v["store"], false);
        assert_eq!(v["reasoning"]["effort"], "low");
        assert_eq!(v["instructions"], "be brief");
        assert_eq!(v["input"][0], serde_json::json!({"role":"user","content":"q1"}));
        assert_eq!(v["input"][1]["role"], "assistant");
        let parts = &v["input"][2]["content"];
        assert_eq!(parts[0], serde_json::json!({"type":"input_text","text":"q2"}));
        assert_eq!(parts[1]["type"], "input_image");
        assert_eq!(parts[1]["image_url"], "data:image/jpeg;base64,/9g=");
        assert_eq!(v["text"]["format"]["type"], "json_schema");
        assert_eq!(v["text"]["format"]["schema"]["type"], "object");
        assert_eq!(v["text"]["format"]["strict"], true);
    }

    #[test]
    fn body_without_schema_has_no_text_and_images_only_still_sends_user_turn() {
        let mut req = request(vec![]);
        req.images = vec![Attachment { id: uuid::Uuid::nil(), jpeg: Bytes::from_static(b"x"), width: 1, height: 1 }];
        let v: serde_json::Value = serde_json::from_slice(&build_body(&req).unwrap()).unwrap();
        assert!(v.get("text").is_none());
        assert_eq!(v["input"][0]["role"], "user");
        assert_eq!(v["input"][0]["content"][0]["type"], "input_image");
    }

    #[test]
    fn too_many_images_rejected() {
        let mut req = request(vec![user("q")]);
        let a = Attachment { id: uuid::Uuid::nil(), jpeg: Bytes::new(), width: 1, height: 1 };
        req.images = vec![a; MAX_INPUT_IMAGES + 1];
        assert!(matches!(build_body(&req), Err(ProctalError::Unsupported(_))));
    }

    #[test]
    fn url_building() {
        let u = |s: &str, k| responses_url(&Url::parse(s).unwrap(), k).to_string();
        assert_eq!(u("https://a.openai.azure.com", ProviderKind::Azure), "https://a.openai.azure.com/openai/v1/responses");
        assert_eq!(u("https://a.openai.azure.com/openai/v1", ProviderKind::Azure), "https://a.openai.azure.com/openai/v1/responses");
        assert_eq!(u("https://a.openai.azure.com/openai", ProviderKind::Azure), "https://a.openai.azure.com/openai/v1/responses");
        assert_eq!(u("https://api.openai.com", ProviderKind::OpenAi), "https://api.openai.com/v1/responses");
        assert_eq!(u("https://api.openai.com/v1", ProviderKind::OpenAi), "https://api.openai.com/v1/responses");
    }

    // ---- local mock server -------------------------------------------------

    /// Serves `script` to every connection: writes each (delay, bytes) step, then closes.
    /// Returns the base URL and the raw requests seen.
    async fn serve(head: &'static str, script: Vec<(u64, Vec<u8>)>) -> (Url, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                        let len = headers
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length: "))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if buf.len() >= pos + 4 + len {
                            break;
                        }
                    }
                }
                seen2.lock().unwrap().push(String::from_utf8_lossy(&buf).into_owned());
                let _ = sock.write_all(head.as_bytes()).await;
                for (delay, bytes) in &script {
                    tokio::time::sleep(Duration::from_millis(*delay)).await;
                    if sock.write_all(bytes).await.is_err() {
                        break;
                    }
                    let _ = sock.flush().await;
                }
            }
        });
        (url, seen)
    }

    const SSE_HEAD: &str = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";

    fn provider(url: &Url, kind: ProviderKind) -> ResponsesProvider {
        let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
        ResponsesProvider::new(client, kind, url, Redacted::new("sekret".into()))
    }

    async fn collect(p: &ResponsesProvider, cancel: CancellationToken) -> Vec<Result<AnswerEvent>> {
        p.stream(request(vec![user("hi")]), cancel).collect().await
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn streams_fixture_in_small_chunks_with_azure_auth() {
        let script = TEXT.as_bytes().chunks(13).map(|c| (0, c.to_vec())).collect();
        let (url, seen) = serve(SSE_HEAD, script).await;
        let got = collect(&provider(&url, ProviderKind::Azure), CancellationToken::new()).await;
        assert_eq!(got.len(), 3, "{got:?}");
        assert_eq!(got[0], Ok(AnswerEvent::Delta("Hello".into())));
        assert!(matches!(got[2], Ok(AnswerEvent::Done { .. })));
        let req = seen.lock().unwrap()[0].clone();
        assert!(req.starts_with("POST /openai/v1/responses "), "{req}");
        assert!(req.to_lowercase().contains("api-key: sekret"));
        assert!(!req.to_lowercase().contains("authorization"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn openai_uses_bearer_header() {
        let (url, seen) = serve(SSE_HEAD, vec![(0, TEXT.as_bytes().to_vec())]).await;
        let got = collect(&provider(&url, ProviderKind::OpenAi), CancellationToken::new()).await;
        assert!(matches!(got.last(), Some(Ok(AnswerEvent::Done { .. }))));
        let req = seen.lock().unwrap()[0].to_lowercase();
        assert!(req.starts_with("post /v1/responses "));
        assert!(req.contains("authorization: bearer sekret"));
        assert!(!req.contains("api-key"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn http_error_maps_to_provider_error_with_message() {
        let body = r#"{"error":{"message":"Incorrect API key","code":"invalid_api_key"}}"#;
        let head: &'static str = Box::leak(
            format!("HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).into_boxed_str(),
        );
        let (url, _) = serve(head, vec![(0, body.as_bytes().to_vec())]).await;
        let got = collect(&provider(&url, ProviderKind::Azure), CancellationToken::new()).await;
        assert_eq!(got, vec![Err(ProctalError::Provider { status: 401, message: "Incorrect API key".into() })]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn redirects_are_not_followed() {
        let (target, target_seen) = serve(SSE_HEAD, vec![(0, TEXT.as_bytes().to_vec())]).await;
        let head: &'static str = Box::leak(
            format!("HTTP/1.1 307 Temporary Redirect\r\nlocation: {target}other\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").into_boxed_str(),
        );
        let (url, seen) = serve(head, vec![]).await;
        let got = collect(&provider(&url, ProviderKind::Azure), CancellationToken::new()).await;
        assert!(matches!(got[0], Err(ProctalError::Provider { status: 307, .. })), "{got:?}");
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert!(target_seen.lock().unwrap().is_empty(), "redirect target must never be contacted");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn truncated_stream_is_an_error() {
        let cut = &TEXT.as_bytes()[..TEXT.find("response.completed").unwrap()];
        let (url, _) = serve(SSE_HEAD, vec![(0, cut.to_vec())]).await;
        let got = collect(&provider(&url, ProviderKind::Azure), CancellationToken::new()).await;
        assert!(matches!(got.last(), Some(Err(ProctalError::Network(m))) if m.contains("ended early")), "{got:?}");
        assert!(got.iter().any(|e| matches!(e, Ok(AnswerEvent::Delta(_)))));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancel_mid_stream_yields_cancelled_and_ends() {
        let first = TEXT[..TEXT.find("event: response.output_text.delta").unwrap()].to_owned()
            + "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"Hi\"}\n\n";
        let (url, _) = serve(SSE_HEAD, vec![(0, first.into_bytes()), (5_000, b"x".to_vec())]).await;
        let cancel = CancellationToken::new();
        let p = provider(&url, ProviderKind::Azure);
        let mut s = p.stream(request(vec![user("hi")]), cancel.clone());
        assert_eq!(s.next().await, Some(Ok(AnswerEvent::Delta("Hi".into()))));
        cancel.cancel();
        let t = tokio::time::timeout(Duration::from_secs(2), s.next()).await.expect("cancel must be prompt");
        assert_eq!(t, Some(Err(ProctalError::Cancelled)));
        assert!(s.next().await.is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancel_before_connect_is_cancelled() {
        let (url, _) = serve(SSE_HEAD, vec![(5_000, b"x".to_vec())]).await;
        let cancel = CancellationToken::new();
        cancel.cancel();
        let got = collect(&provider(&url, ProviderKind::Azure), cancel).await;
        assert_eq!(got, vec![Err(ProctalError::Cancelled)]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn connection_refused_is_network_error() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}", l.local_addr().unwrap())).unwrap();
        drop(l);
        let got = collect(&provider(&url, ProviderKind::Azure), CancellationToken::new()).await;
        assert!(matches!(got[0], Err(ProctalError::Network(_))));
    }
}
