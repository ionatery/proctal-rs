//! OpenAI Responses API streaming (Azure OpenAI v1 and api.openai.com).
//! Wire structs are hand-written with serde; SSE parsing is `crate::sse`.

use std::collections::VecDeque;

use base64::Engine as _;
use bytes::Bytes;
use futures::stream::{self, BoxStream, StreamExt};
use reqwest::header::{HeaderName, HeaderValue, ACCEPT, CONTENT_TYPE};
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
    JsonSchema {
        name: &'static str,
        schema: &'a serde_json::Value,
        strict: bool,
    },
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
    InputText {
        text: &'a str,
    },
    InputImage {
        image_url: String,
        detail: &'static str,
    },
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
        return Err(ProctalError::Unsupported(format!(
            "more than {MAX_INPUT_IMAGES} images"
        )));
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
        input.push(WireMessage {
            role: "user",
            content: WireContent::Parts(image_parts().collect()),
        });
    }
    let body = WireRequest {
        model: &req.model,
        instructions: &req.instructions,
        input,
        reasoning: WireReasoning {
            effort: effort(req.reasoning),
        },
        text: req.json_schema.as_ref().map(|schema| WireText {
            format: WireFormat::JsonSchema {
                name: "response",
                schema,
                strict: true,
            },
        }),
        stream: true,
        store: false,
    };
    serde_json::to_vec(&body)
        .map_err(|e| ProctalError::Unsupported(format!("request encoding: {e}")))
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
                return vec![Err(ProctalError::Network(format!(
                    "unreadable stream event: {e}"
                )))];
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
                        r.usage.map(|u| Usage {
                            input_tokens: u.input_tokens,
                            output_tokens: u.output_tokens,
                        }),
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
                vec![Err(ProctalError::Provider {
                    status: 200,
                    message,
                })]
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
    pub fn new(
        client: reqwest::Client,
        kind: ProviderKind,
        endpoint: &Url,
        key: Redacted<String>,
    ) -> Self {
        Self {
            client,
            url: responses_url(endpoint, kind),
            kind,
            key,
        }
    }

    fn request(&self, body: Vec<u8>) -> Result<reqwest::RequestBuilder> {
        let (name, value) = super::auth_header(self.kind, self.key.expose());
        let name = HeaderName::from_static(name);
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

/// Upper bound on the error body that is read and shown.
const ERROR_BODY_CAP: usize = 64 * 1024;

/// Reads at most `ERROR_BODY_CAP` bytes of a non-2xx body; aborts promptly on cancel.
async fn read_error_body(
    mut resp: reqwest::Response,
    cancel: &CancellationToken,
) -> Result<String> {
    let mut buf = Vec::new();
    while buf.len() < ERROR_BODY_CAP {
        let chunk = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(ProctalError::Cancelled),
            c = resp.chunk() => c,
        };
        match chunk {
            Ok(Some(c)) => {
                let room = ERROR_BODY_CAP - buf.len();
                buf.extend_from_slice(&c[..c.len().min(room)]);
            }
            _ => break,
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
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
                        let body = match read_error_body(resp, &self.cancel).await {
                            Ok(b) => b,
                            Err(e) => return Some(Err(e)),
                        };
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
                            if self.parser.overflowed() {
                                self.pending.push_back(Err(ProctalError::Network(
                                    "the server sent an oversized stream event".into(),
                                )));
                                self.decoder.complete = true;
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
        stream::unfold(run, |mut run| async move {
            run.next().await.map(|item| (item, run))
        })
        .boxed()
    }
}

#[cfg(test)]
#[cfg(test)]
#[path = "responses_tests.rs"]
mod tests;
