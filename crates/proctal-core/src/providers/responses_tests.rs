//! Tests for `responses.rs`: wire format, SSE decoding and a local mock HTTP server.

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
    ChatMessage {
        role: Role::User,
        text: t.into(),
    }
}

#[test]
fn text_fixture_decodes_at_any_chunking() {
    let want = vec![
        Ok(AnswerEvent::Delta("Hello".into())),
        Ok(AnswerEvent::Delta(", wörld 🦀".into())),
        Ok(AnswerEvent::Done {
            usage: Some(Usage {
                input_tokens: 12,
                output_tokens: 5,
            }),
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
        Err(ProctalError::Provider {
            status: 200,
            message: "The model is overloaded.".into()
        })
    );
    assert_eq!(got.len(), 2);
}

#[test]
fn completed_only_recovers_text_from_final_object() {
    let got = decode_all(COMPLETED_ONLY, 1000);
    assert_eq!(got[0], Ok(AnswerEvent::Delta("{\"ok\":true}".into())));
    assert_eq!(
        got[1],
        Ok(AnswerEvent::Done {
            usage: Some(Usage {
                input_tokens: 3,
                output_tokens: 4
            }),
            tier: None
        })
    );
}

#[test]
fn malformed_event_is_a_network_error() {
    let got = Decoder::default().decode("{not json");
    assert!(matches!(got[0], Err(ProctalError::Network(_))));
}

#[test]
fn body_has_expected_shape() {
    let mut req = request(vec![
        user("q1"),
        ChatMessage {
            role: Role::Assistant,
            text: "a1".into(),
        },
        user("q2"),
    ]);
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
    assert_eq!(
        v["input"][0],
        serde_json::json!({"role":"user","content":"q1"})
    );
    assert_eq!(v["input"][1]["role"], "assistant");
    let parts = &v["input"][2]["content"];
    assert_eq!(
        parts[0],
        serde_json::json!({"type":"input_text","text":"q2"})
    );
    assert_eq!(parts[1]["type"], "input_image");
    assert_eq!(parts[1]["image_url"], "data:image/jpeg;base64,/9g=");
    assert_eq!(v["text"]["format"]["type"], "json_schema");
    assert_eq!(v["text"]["format"]["schema"]["type"], "object");
    assert_eq!(v["text"]["format"]["strict"], true);
}

#[test]
fn body_without_schema_has_no_text_and_images_only_still_sends_user_turn() {
    let mut req = request(vec![]);
    req.images = vec![Attachment {
        id: uuid::Uuid::nil(),
        jpeg: Bytes::from_static(b"x"),
        width: 1,
        height: 1,
    }];
    let v: serde_json::Value = serde_json::from_slice(&build_body(&req).unwrap()).unwrap();
    assert!(v.get("text").is_none());
    assert_eq!(v["input"][0]["role"], "user");
    assert_eq!(v["input"][0]["content"][0]["type"], "input_image");
}

#[test]
fn too_many_images_rejected() {
    let mut req = request(vec![user("q")]);
    let a = Attachment {
        id: uuid::Uuid::nil(),
        jpeg: Bytes::new(),
        width: 1,
        height: 1,
    };
    req.images = vec![a; MAX_INPUT_IMAGES + 1];
    assert!(matches!(
        build_body(&req),
        Err(ProctalError::Unsupported(_))
    ));
}

#[test]
fn url_building() {
    let u = |s: &str, k| responses_url(&Url::parse(s).unwrap(), k).to_string();
    assert_eq!(
        u("https://a.openai.azure.com", ProviderKind::Azure),
        "https://a.openai.azure.com/openai/v1/responses"
    );
    assert_eq!(
        u("https://a.openai.azure.com/openai/v1", ProviderKind::Azure),
        "https://a.openai.azure.com/openai/v1/responses"
    );
    assert_eq!(
        u("https://a.openai.azure.com/openai", ProviderKind::Azure),
        "https://a.openai.azure.com/openai/v1/responses"
    );
    assert_eq!(
        u("https://api.openai.com", ProviderKind::OpenAi),
        "https://api.openai.com/v1/responses"
    );
    assert_eq!(
        u("https://api.openai.com/v1", ProviderKind::OpenAi),
        "https://api.openai.com/v1/responses"
    );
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
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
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
            seen2
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buf).into_owned());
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

const SSE_HEAD: &str =
    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";

fn provider(url: &Url, kind: ProviderKind) -> ResponsesProvider {
    crate::providers::ws::install_crypto_provider();
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    ResponsesProvider::new(client, kind, url, Redacted::new("sekret".into()))
}

async fn collect(p: &ResponsesProvider, cancel: CancellationToken) -> Vec<Result<AnswerEvent>> {
    p.stream(request(vec![user("hi")]), cancel).collect().await
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_fixture_in_small_chunks_with_azure_auth() {
    let script = TEXT
        .as_bytes()
        .chunks(13)
        .map(|c| (0, c.to_vec()))
        .collect();
    let (url, seen) = serve(SSE_HEAD, script).await;
    let got = collect(
        &provider(&url, ProviderKind::Azure),
        CancellationToken::new(),
    )
    .await;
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
    let got = collect(
        &provider(&url, ProviderKind::OpenAi),
        CancellationToken::new(),
    )
    .await;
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
    let got = collect(
        &provider(&url, ProviderKind::Azure),
        CancellationToken::new(),
    )
    .await;
    assert_eq!(
        got,
        vec![Err(ProctalError::Provider {
            status: 401,
            message: "Incorrect API key".into()
        })]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn redirects_are_not_followed() {
    let (target, target_seen) = serve(SSE_HEAD, vec![(0, TEXT.as_bytes().to_vec())]).await;
    let head: &'static str = Box::leak(
        format!("HTTP/1.1 307 Temporary Redirect\r\nlocation: {target}other\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").into_boxed_str(),
    );
    let (url, seen) = serve(head, vec![]).await;
    let got = collect(
        &provider(&url, ProviderKind::Azure),
        CancellationToken::new(),
    )
    .await;
    assert!(
        matches!(got[0], Err(ProctalError::Provider { status: 307, .. })),
        "{got:?}"
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(
        target_seen.lock().unwrap().is_empty(),
        "redirect target must never be contacted"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn truncated_stream_is_an_error() {
    let cut = &TEXT.as_bytes()[..TEXT.find("response.completed").unwrap()];
    let (url, _) = serve(SSE_HEAD, vec![(0, cut.to_vec())]).await;
    let got = collect(
        &provider(&url, ProviderKind::Azure),
        CancellationToken::new(),
    )
    .await;
    assert!(
        matches!(got.last(), Some(Err(ProctalError::Network(m))) if m.contains("ended early")),
        "{got:?}"
    );
    assert!(got.iter().any(|e| matches!(e, Ok(AnswerEvent::Delta(_)))));
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_mid_stream_yields_cancelled_and_ends() {
    let first = TEXT[..TEXT.find("event: response.output_text.delta").unwrap()].to_owned()
        + "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"Hi\"}\n\n";
    let (url, _) = serve(
        SSE_HEAD,
        vec![(0, first.into_bytes()), (5_000, b"x".to_vec())],
    )
    .await;
    let cancel = CancellationToken::new();
    let p = provider(&url, ProviderKind::Azure);
    let mut s = p.stream(request(vec![user("hi")]), cancel.clone());
    assert_eq!(s.next().await, Some(Ok(AnswerEvent::Delta("Hi".into()))));
    cancel.cancel();
    let t = tokio::time::timeout(Duration::from_secs(2), s.next())
        .await
        .expect("cancel must be prompt");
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
    let got = collect(
        &provider(&url, ProviderKind::Azure),
        CancellationToken::new(),
    )
    .await;
    assert!(matches!(got[0], Err(ProctalError::Network(_))));
}
