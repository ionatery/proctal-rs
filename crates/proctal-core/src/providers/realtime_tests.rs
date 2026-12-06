//! Tests for `realtime.rs`: GA event fixtures and a local mock WebSocket server.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};

// ---- protocol fixtures -----------------------------------------------------

#[test]
fn parses_ga_events() {
    assert_eq!(
        parse_event(r#"{"type":"session.created","session":{"type":"transcription"}}"#),
        ServerEvent::SessionCreated
    );
    assert_eq!(
        parse_event(r#"{"type":"session.updated","event_id":"e1"}"#),
        ServerEvent::SessionUpdated
    );
    assert_eq!(
        parse_event(
            r#"{"type":"input_audio_buffer.committed","event_id":"e","item_id":"item_9","previous_item_id":null}"#
        ),
        ServerEvent::Committed {
            item_id: "item_9".into()
        }
    );
    assert_eq!(
        parse_event(
            r#"{"type":"conversation.item.input_audio_transcription.delta","item_id":"item_9","content_index":0,"delta":"Hel"}"#
        ),
        ServerEvent::Delta {
            item_id: "item_9".into(),
            delta: "Hel".into()
        }
    );
    assert_eq!(
        parse_event(
            r#"{"type":"conversation.item.input_audio_transcription.completed","item_id":"item_9","content_index":0,"transcript":"Hello there.","usage":{"type":"tokens"}}"#
        ),
        ServerEvent::Completed {
            item_id: "item_9".into(),
            transcript: "Hello there.".into()
        }
    );
    assert_eq!(
        parse_event(
            r#"{"type":"conversation.item.input_audio_transcription.failed","item_id":"i","error":{"type":"x","message":"bad audio"}}"#
        ),
        ServerEvent::Failed {
            item_id: "i".into(),
            message: "bad audio".into()
        }
    );
    assert_eq!(
        parse_event(
            r#"{"type":"error","error":{"type":"invalid_request_error","code":"input_audio_buffer_commit_empty","message":"empty"}}"#
        ),
        ServerEvent::Error {
            code: Some("input_audio_buffer_commit_empty".into()),
            message: "empty".into()
        }
    );
    assert_eq!(
        parse_event(r#"{"type":"rate_limits.updated"}"#),
        ServerEvent::Other
    );
    assert_eq!(parse_event("not json"), ServerEvent::Other);
}

#[test]
fn session_update_shapes() {
    let hints = vec![
        "Kubernetes".into(),
        " kubernetes ".into(),
        "<b>SQL</b>\nJoin".into(),
        String::new(),
    ];
    let v: Value = serde_json::from_str(&session_update(
        ProviderKind::Azure,
        "m",
        "en",
        &hints,
        false,
    ))
    .unwrap();
    assert_eq!(v["type"], "session.update");
    assert_eq!(v["session"]["type"], "transcription");
    let input = &v["session"]["audio"]["input"];
    assert_eq!(input["format"], json!({"type":"audio/pcm","rate":24000}));
    assert!(input["turn_detection"].is_null());
    assert_eq!(input["transcription"]["model"], "m");
    assert_eq!(input["transcription"]["languages"], json!(["en"]));
    assert_eq!(
        input["transcription"]["keywords"],
        json!(["Kubernetes", "bSQL/b Join"])
    );

    let v: Value = serde_json::from_str(&session_update(
        ProviderKind::OpenAi,
        "gpt-4o-transcribe",
        "de",
        &hints,
        false,
    ))
    .unwrap();
    let t = &v["session"]["audio"]["input"]["transcription"];
    assert_eq!(t["language"], "de");
    assert_eq!(t["prompt"], "Vocabulary: Kubernetes, bSQL/b Join");

    let v: Value =
        serde_json::from_str(&session_update(ProviderKind::Azure, "m", "", &[], false)).unwrap();
    assert!(v["session"]["audio"]["input"]["transcription"]
        .get("keywords")
        .is_none());
    assert!(v["session"]["audio"]["input"]["transcription"]
        .get("prompt")
        .is_none());
}

#[test]
fn spoken_math_adds_a_latex_prompt() {
    let hints = vec!["SQL".to_string()];
    for kind in [ProviderKind::Azure, ProviderKind::OpenAi] {
        let v: Value =
            serde_json::from_str(&session_update(kind, "m", "en", &hints, true)).unwrap();
        let prompt = v["session"]["audio"]["input"]["transcription"]["prompt"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(
            prompt.contains("LaTeX") && prompt.contains("$...$"),
            "{prompt}"
        );
        assert_eq!(
            prompt.contains("Vocabulary: SQL"),
            kind == ProviderKind::OpenAi
        );
    }
    // gpt-realtime-whisper rejects `prompt`.
    let v: Value = serde_json::from_str(&session_update(
        ProviderKind::Azure,
        "gpt-realtime-whisper",
        "en",
        &[],
        true,
    ))
    .unwrap();
    assert!(v["session"]["audio"]["input"]["transcription"]
        .get("prompt")
        .is_none());
}

#[test]
fn append_is_base64() {
    let v: Value = serde_json::from_str(&append_msg(&[1, 2, 3, 4])).unwrap();
    assert_eq!(v["type"], "input_audio_buffer.append");
    assert_eq!(v["audio"], "AQIDBA==");
}

#[test]
fn fatal_classification() {
    let p = |status| ProctalError::Provider {
        status,
        message: String::new(),
    };
    assert!(is_fatal(&p(401)) && is_fatal(&p(403)) && is_fatal(&p(404)) && is_fatal(&p(0)));
    assert!(!is_fatal(&p(429)) && !is_fatal(&p(503)));
    assert!(!is_fatal(&ProctalError::Network("x".into())));
    assert!(
        matches!(explain(p(401)), ProctalError::Provider { status: 401, message } if message.contains("key"))
    );
}

// ---- mock server -----------------------------------------------------------

#[derive(Debug)]
enum Seen {
    Conn(usize),
    Update(Value),
    Append(Vec<u8>),
    Commit,
    Closed,
}

#[derive(Clone, Default)]
struct Behavior {
    respond: bool,
    /// Drop the first connection after this many appends.
    drop_first_after_appends: Option<usize>,
    reject_status: Option<u16>,
}

async fn spawn_mock(b: Behavior) -> (String, UnboundedReceiver<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/openai/v1/realtime?intent=transcription",
        listener.local_addr().unwrap()
    );
    let (tx, rx) = mpsc::unbounded_channel();
    let conns = Arc::new(AtomicUsize::new(0));
    let items = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                return;
            };
            let (tx, b, conns, items) = (tx.clone(), b.clone(), conns.clone(), items.clone());
            tokio::spawn(async move {
                let n = conns.fetch_add(1, Ordering::SeqCst) + 1;
                let reject = b.reject_status;
                let cb = move |req: &Request,
                               resp: Response|
                      -> std::result::Result<Response, ErrorResponse> {
                    assert!(req.headers().contains_key("api-key"));
                    match reject {
                        Some(s) => Err(tokio_tungstenite::tungstenite::http::Response::builder()
                            .status(s)
                            .body(Some("denied".to_owned()))
                            .unwrap()),
                        None => Ok(resp),
                    }
                };
                let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(sock, cb).await else {
                    return;
                };
                let _ = tx.send(Seen::Conn(n));
                let _ = ws
                    .send(Message::text(r#"{"type":"session.created"}"#))
                    .await;
                let mut appends = 0;
                while let Some(Ok(msg)) = ws.next().await {
                    let Message::Text(t) = msg else {
                        if matches!(msg, Message::Close(_)) {
                            break;
                        }
                        continue;
                    };
                    let v: Value = serde_json::from_str(t.as_str()).unwrap();
                    match v["type"].as_str().unwrap() {
                        "session.update" => {
                            let _ = tx.send(Seen::Update(v));
                            let _ = ws
                                .send(Message::text(r#"{"type":"session.updated"}"#))
                                .await;
                        }
                        "input_audio_buffer.append" => {
                            let bytes = base64::engine::general_purpose::STANDARD
                                .decode(v["audio"].as_str().unwrap())
                                .unwrap();
                            let _ = tx.send(Seen::Append(bytes));
                            appends += 1;
                            if n == 1 && Some(appends) == b.drop_first_after_appends {
                                return; // drops the socket without a close handshake
                            }
                        }
                        "input_audio_buffer.commit" => {
                            let _ = tx.send(Seen::Commit);
                            let id = format!("item-{}", items.fetch_add(1, Ordering::SeqCst) + 1);
                            let ev = json!({"type":"input_audio_buffer.committed","item_id":id});
                            let _ = ws.send(Message::text(ev.to_string())).await;
                            if b.respond {
                                for d in ["hello ", "world"] {
                                    let ev = json!({"type":"conversation.item.input_audio_transcription.delta","item_id":id,"delta":d});
                                    let _ = ws.send(Message::text(ev.to_string())).await;
                                }
                                let ev = json!({"type":"conversation.item.input_audio_transcription.completed","item_id":id,"transcript":"hello world"});
                                let _ = ws.send(Message::text(ev.to_string())).await;
                            }
                        }
                        _ => {}
                    }
                }
                let _ = tx.send(Seen::Closed);
            });
        }
    });
    (url, rx)
}

fn fast() -> Timing {
    Timing {
        backoff_base: Duration::from_millis(20),
        backoff_max: Duration::from_millis(100),
        drain: Duration::from_millis(800),
        tick: Duration::from_millis(20),
        ..Timing::default()
    }
}

fn frame(tag: u8, rms: f32) -> AudioFrame {
    AudioFrame {
        speaker: Speaker::Interviewer,
        pcm16: Bytes::from(vec![tag; 4800]),
        rms,
    }
}

struct Harness {
    audio: mpsc::UnboundedSender<AudioFrame>,
    cancel: CancellationToken,
    events: BoxStream<'static, TranscriptionEvent>,
    seen: UnboundedReceiver<Seen>,
}

async fn harness(b: Behavior, timing: Timing) -> Harness {
    let (url, seen) = spawn_mock(b).await;
    let provider = RealtimeTranscription::for_test(url, ProviderKind::Azure, timing);
    let (audio, arx) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let events = provider.run(
        Speaker::Interviewer,
        vec!["Rust".into()],
        stream::unfold(arx, |mut r| async move { r.recv().await.map(|f| (f, r)) }).boxed(),
        cancel.clone(),
    );
    Harness {
        audio,
        cancel,
        events,
        seen,
    }
}

impl Harness {
    async fn event(&mut self) -> Option<TranscriptionEvent> {
        tokio::time::timeout(Duration::from_secs(5), self.events.next())
            .await
            .expect("event timeout")
    }
    async fn seen(&mut self) -> Seen {
        tokio::time::timeout(Duration::from_secs(5), self.seen.recv())
            .await
            .expect("seen timeout")
            .unwrap()
    }
    fn send(&self, tag: u8, rms: f32) {
        self.audio.send(frame(tag, rms)).unwrap();
    }
}

#[tokio::test]
async fn gated_audio_commit_and_transcription_events() {
    let mut h = harness(
        Behavior {
            respond: true,
            ..Default::default()
        },
        fast(),
    )
    .await;
    assert!(matches!(h.seen().await, Seen::Conn(1)));
    let Seen::Update(u) = h.seen().await else {
        panic!("expected session.update")
    };
    assert_eq!(
        u["session"]["audio"]["input"]["transcription"]["model"],
        "test-model"
    );
    assert_eq!(
        u["session"]["audio"]["input"]["transcription"]["keywords"],
        json!(["Rust"])
    );

    for t in 1..=5 {
        h.send(t, 0.0); // silence: only the last three survive as pre-roll
    }
    h.send(50, 0.2);
    for t in 60..67 {
        h.send(t, 0.0); // 700 ms hangover
    }
    let mut tags = Vec::new();
    loop {
        match h.seen().await {
            Seen::Append(b) => tags.push(b[0]),
            Seen::Commit => break,
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(tags, vec![3, 4, 5, 50, 60, 61, 62, 63, 64, 65, 66]);
    // The committed ack reserves the item's place before any text exists.
    assert_eq!(
        h.event().await,
        Some(TranscriptionEvent::Partial {
            item_id: "item-1".into(),
            text: String::new()
        })
    );
    assert_eq!(
        h.event().await,
        Some(TranscriptionEvent::Partial {
            item_id: "item-1".into(),
            text: "hello ".into()
        })
    );
    assert_eq!(
        h.event().await,
        Some(TranscriptionEvent::Partial {
            item_id: "item-1".into(),
            text: "hello world".into()
        })
    );
    assert_eq!(
        h.event().await,
        Some(TranscriptionEvent::Final {
            item_id: "item-1".into(),
            text: "hello world".into()
        })
    );
    // Pure silence afterwards sends nothing.
    for t in 0..20 {
        h.send(t, 0.0);
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(h.seen.try_recv().is_err());
}

#[tokio::test]
async fn cancel_flushes_commit_and_final_then_ends() {
    let mut h = harness(
        Behavior {
            respond: true,
            ..Default::default()
        },
        fast(),
    )
    .await;
    h.send(1, 0.3);
    h.send(2, 0.3);
    let mut appends = 0;
    while appends < 2 {
        if let Seen::Append(_) = h.seen().await {
            appends += 1;
        }
    }
    h.cancel.cancel();
    assert!(matches!(h.seen().await, Seen::Commit));
    let mut finals = Vec::new();
    while let Some(ev) = h.event().await {
        if let TranscriptionEvent::Final { text, .. } = ev {
            finals.push(text);
        }
    }
    assert_eq!(finals, vec!["hello world".to_string()]);
}

#[tokio::test]
async fn cancel_ends_stream_even_if_server_never_transcribes() {
    // respond=false: the commit is acknowledged but no transcription ever follows.
    let mut h = harness(
        Behavior::default(),
        Timing {
            drain: Duration::from_millis(100),
            ..fast()
        },
    )
    .await;
    h.send(1, 0.3);
    while !matches!(h.seen().await, Seen::Append(_)) {}
    h.cancel.cancel();
    while h.event().await.is_some() {}
}

#[tokio::test]
async fn reconnects_and_replays_audio() {
    let b = Behavior {
        respond: true,
        drop_first_after_appends: Some(2),
        ..Default::default()
    };
    let mut h = harness(b, fast()).await;
    assert!(matches!(h.seen().await, Seen::Conn(1)));
    for t in 1..=4 {
        h.send(t, 0.3);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        h.event().await,
        Some(TranscriptionEvent::Reconnecting { attempt: 1 })
    );
    // Stop only once the second connection is up: stopping while the reconnect is still in
    // progress is a different case, and racing it made this test flaky on slow runners.
    let mut tags = Vec::new();
    loop {
        match h.seen().await {
            Seen::Conn(2) => break,
            Seen::Commit => panic!("committed before reconnecting"),
            _ => {}
        }
    }
    h.cancel.cancel();
    loop {
        match h.seen().await {
            Seen::Append(b) => tags.push(b[0]),
            Seen::Commit => break,
            _ => {}
        }
    }
    assert_eq!(tags, vec![1, 2, 3, 4], "nothing lost across the reconnect");
}

#[tokio::test]
async fn rejected_key_is_a_provider_error_and_ends() {
    let mut h = harness(
        Behavior {
            reject_status: Some(401),
            ..Default::default()
        },
        fast(),
    )
    .await;
    match h.event().await {
        Some(TranscriptionEvent::Error(ProctalError::Provider {
            status: 401,
            message,
        })) => {
            assert!(message.contains("key"), "{message}");
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(h.event().await, None);
}

#[tokio::test]
async fn unreachable_server_retries_then_errors_as_network() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/x", l.local_addr().unwrap());
    drop(l);
    let t = Timing {
        max_attempts: 2,
        ..fast()
    };
    let provider = RealtimeTranscription::for_test(url, ProviderKind::OpenAi, t);
    let mut ev = provider.run(
        Speaker::Candidate,
        vec![],
        stream::pending().boxed(),
        CancellationToken::new(),
    );
    assert_eq!(
        ev.next().await,
        Some(TranscriptionEvent::Reconnecting { attempt: 1 })
    );
    assert_eq!(
        ev.next().await,
        Some(TranscriptionEvent::Reconnecting { attempt: 2 })
    );
    assert!(matches!(
        ev.next().await,
        Some(TranscriptionEvent::Error(ProctalError::Network(_)))
    ));
    assert_eq!(ev.next().await, None);
}

#[tokio::test]
async fn rotates_session_without_losing_audio() {
    let t = Timing {
        rotate_after: Duration::from_millis(400),
        rotate_grace: Duration::from_millis(100),
        ..fast()
    };
    let mut h = harness(
        Behavior {
            respond: true,
            ..Default::default()
        },
        t,
    )
    .await;
    h.send(1, 0.3);
    // Speech is flushed with a commit on session 1, then session 2 opens.
    let mut saw_commit = false;
    loop {
        match h.seen().await {
            Seen::Commit => saw_commit = true,
            Seen::Conn(2) => break,
            _ => {}
        }
    }
    assert!(saw_commit, "pending speech is committed before rotating");
    h.send(9, 0.3);
    loop {
        if let Seen::Append(b) = h.seen().await {
            assert_eq!(b[0], 9);
            break;
        }
    }
}

#[tokio::test]
async fn dropping_the_stream_closes_the_socket() {
    let mut h = harness(Behavior::default(), fast()).await;
    h.send(1, 0.3);
    while !matches!(h.seen().await, Seen::Append(_)) {}
    let Harness {
        events,
        mut seen,
        audio: _audio,
        cancel: _cancel,
    } = h;
    drop(events);
    loop {
        match tokio::time::timeout(Duration::from_secs(5), seen.recv())
            .await
            .unwrap()
        {
            Some(Seen::Closed) => break,
            Some(_) => {}
            None => panic!("mock ended"),
        }
    }
}
