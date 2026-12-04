//! Realtime transcription over the OpenAI / Azure OpenAI GA realtime WebSocket
//! (`/realtime?intent=transcription`; the beta schema is gone).
//!
//! Pipeline: audio frames -> `SpeechGate` (local RMS gate, nothing is sent while silent)
//! -> `input_audio_buffer.append` / `.commit` -> `...input_audio_transcription.delta` /
//! `.completed` -> `TranscriptionEvent`.
//!
//! Turn detection is **off** on the server (`turn_detection: null`): the local gate decides
//! segment boundaries and commits explicitly. Server VAD would need the silence streamed to
//! it (billable), would double-segment our already gated audio, and would make cancel/rotate
//! flushes racy. This matches the previous C# client.
//!
//! One task owns everything (gate, outbox, socket, item tracking). While the socket is down
//! it keeps consuming audio through the gate into a bounded backlog and flushes it on
//! reconnect; the uncommitted tail of a dropped session is replayed. Sessions are rotated
//! before the server's session time limit. Dropping the returned stream aborts everything;
//! cancelling the token flushes, waits briefly for the final texts, then ends the stream.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use futures::stream::{self, BoxStream};
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use super::vad::{GateOut, SpeechGate};
use super::ws::{auth_request, map_ws_err, open_socket, realtime_url, WsStream};
use super::TranscriptionConnection;
use crate::{
    AudioFrame, ProctalError, ProviderKind, Redacted, Result, Speaker, TranscriptionEvent,
    TranscriptionProvider,
};

/// Rotate the session this long after it started. Azure documents a 30 minute maximum
/// realtime session (OpenAI 60), so 25 minutes leaves a margin on both.
pub const SESSION_ROTATE_AFTER: Duration = Duration::from_secs(25 * 60);

const MAX_HINTS: usize = 40;
const MAX_HINT_CHARS: usize = 80;

#[derive(Debug, Clone)]
pub(crate) struct Timing {
    pub connect_try: Duration,
    pub handshake: Duration,
    pub backoff_base: Duration,
    pub backoff_max: Duration,
    /// Consecutive failed attempts before giving up with an error.
    pub max_attempts: u32,
    pub rotate_after: Duration,
    /// After `rotate_after`, wait at most this long for the speaker to pause.
    pub rotate_grace: Duration,
    /// How long cancel / rotation waits for outstanding final texts.
    pub drain: Duration,
    /// A committed item without a final after this long is given up on.
    pub item_timeout: Duration,
    pub send_timeout: Duration,
    pub ping_every: Duration,
    pub tick: Duration,
    /// Audio kept while the socket is down (ms).
    pub max_backlog_ms: u32,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            connect_try: Duration::from_secs(5),
            handshake: Duration::from_secs(15),
            backoff_base: Duration::from_millis(500),
            backoff_max: Duration::from_secs(8),
            max_attempts: 8,
            rotate_after: SESSION_ROTATE_AFTER,
            rotate_grace: Duration::from_secs(60),
            drain: Duration::from_secs(5),
            item_timeout: Duration::from_secs(60),
            send_timeout: Duration::from_secs(10),
            ping_every: Duration::from_secs(20),
            tick: Duration::from_millis(250),
            max_backlog_ms: 60_000,
        }
    }
}

#[derive(Debug, Clone)]
struct Config {
    url: String,
    kind: ProviderKind,
    key: Redacted<String>,
    model: String,
    language: String,
    /// Ask the model to write dictated formulas as LaTeX inside `$...$`.
    math: bool,
    timing: Timing,
    threshold: f32,
}

/// Real `TranscriptionProvider`.
#[derive(Debug, Clone)]
pub struct RealtimeTranscription {
    cfg: Config,
}

impl RealtimeTranscription {
    pub fn new(conn: &TranscriptionConnection, language: &str, spoken_math: bool) -> Result<Self> {
        Ok(Self {
            cfg: Config {
                url: realtime_url(conn)?,
                kind: conn.provider,
                key: conn.key.clone(),
                model: conn.model.clone(),
                language: language.trim().to_owned(),
                math: spoken_math,
                timing: Timing::default(),
                threshold: super::vad::DEFAULT_THRESHOLD,
            },
        })
    }

    #[cfg(test)]
    fn for_test(url: String, kind: ProviderKind, timing: Timing) -> Self {
        Self {
            cfg: Config {
                url,
                kind,
                key: Redacted::new("test-key".into()),
                model: "test-model".into(),
                language: "en".into(),
                math: false,
                timing,
                threshold: super::vad::DEFAULT_THRESHOLD,
            },
        }
    }
}

impl TranscriptionProvider for RealtimeTranscription {
    fn run(
        &self,
        speaker: Speaker,
        hints: Vec<String>,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancellationToken,
    ) -> BoxStream<'static, TranscriptionEvent> {
        let (tx, rx) = mpsc::channel(256);
        let abort = CancellationToken::new();
        let guard = abort.clone().drop_guard();
        let pipeline = Pipeline::new(self.cfg.clone(), speaker, hints, audio, cancel, abort, tx);
        tokio::spawn(pipeline.run());
        // The guard travels with the stream: dropping the stream aborts the pipeline.
        stream::unfold((rx, guard), |(mut rx, guard)| async move {
            rx.recv().await.map(|ev| (ev, (rx, guard)))
        })
        .boxed()
    }
}

// ---------------------------------------------------------------------------
// Wire protocol (GA schema)
// ---------------------------------------------------------------------------

fn clean_hints(hints: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for h in hints {
        let h: String = h
            .chars()
            .filter(|c| !matches!(c, '<' | '>'))
            .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
            .collect();
        let h: String = h.trim().chars().take(MAX_HINT_CHARS).collect();
        if h.is_empty() || out.iter().any(|o| o.eq_ignore_ascii_case(&h)) {
            continue;
        }
        out.push(h);
        if out.len() == MAX_HINTS {
            break;
        }
    }
    out
}

/// Appended to the transcription prompt when spoken maths is on.
const MATH_PROMPT: &str = "The speaker may dictate mathematical formulas. Write maths in LaTeX inside $...$, for example $x^2$, $\\frac{a}{b}$, $\\sqrt{n}$ and $O(n \\log n)$; write everything else as plain text.";

/// GA `session.update` for a transcription session: PCM16 at 24 kHz, no server turn
/// detection. Azure's newer live-transcription models take `languages` / `keywords` / `delay`;
/// OpenAI's transcription models take `language`. Both take a free-form `prompt` (recording
/// context) except `gpt-realtime-whisper`, which rejects it, so the math hint is skipped there.
pub(crate) fn session_update(
    kind: ProviderKind,
    model: &str,
    language: &str,
    hints: &[String],
    math: bool,
) -> String {
    let hints = clean_hints(hints);
    let mut transcription = serde_json::Map::new();
    transcription.insert("model".into(), json!(model));
    let mut prompt = Vec::new();
    match kind {
        ProviderKind::Azure => {
            transcription.insert("delay".into(), json!("low"));
            if !language.is_empty() {
                transcription.insert("languages".into(), json!([language]));
            }
            if !hints.is_empty() {
                transcription.insert("keywords".into(), json!(hints));
            }
        }
        ProviderKind::OpenAi => {
            if !language.is_empty() {
                transcription.insert("language".into(), json!(language));
            }
            if !hints.is_empty() {
                prompt.push(format!("Vocabulary: {}", hints.join(", ")));
            }
        }
    }
    if math && !model.contains("realtime-whisper") {
        prompt.push(MATH_PROMPT.to_string());
    }
    if !prompt.is_empty() {
        transcription.insert("prompt".into(), json!(prompt.join(" ")));
    }
    json!({
        "type": "session.update",
        "session": {
            "type": "transcription",
            "audio": { "input": {
                "format": { "type": "audio/pcm", "rate": 24000 },
                "turn_detection": null,
                "transcription": Value::Object(transcription),
            }}
        }
    })
    .to_string()
}

fn append_msg(pcm: &[u8]) -> String {
    let audio = base64::engine::general_purpose::STANDARD.encode(pcm);
    format!(r#"{{"type":"input_audio_buffer.append","audio":"{audio}"}}"#)
}

const COMMIT_MSG: &str = r#"{"type":"input_audio_buffer.commit"}"#;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ServerEvent {
    SessionCreated,
    SessionUpdated,
    Committed {
        item_id: String,
    },
    Delta {
        item_id: String,
        delta: String,
    },
    Completed {
        item_id: String,
        transcript: String,
    },
    Failed {
        item_id: String,
        message: String,
    },
    Error {
        code: Option<String>,
        message: String,
    },
    Other,
}

pub(crate) fn parse_event(text: &str) -> ServerEvent {
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        return ServerEvent::Other;
    };
    let s = |p: &str| v.pointer(p).and_then(Value::as_str).map(str::to_owned);
    let item = || s("/item_id").unwrap_or_default();
    match v.get("type").and_then(Value::as_str) {
        Some("session.created" | "transcription_session.created") => ServerEvent::SessionCreated,
        Some("session.updated" | "transcription_session.updated") => ServerEvent::SessionUpdated,
        Some("input_audio_buffer.committed") => ServerEvent::Committed { item_id: item() },
        Some("conversation.item.input_audio_transcription.delta") => ServerEvent::Delta {
            item_id: item(),
            delta: s("/delta").unwrap_or_default(),
        },
        Some("conversation.item.input_audio_transcription.completed") => ServerEvent::Completed {
            item_id: item(),
            transcript: s("/transcript").unwrap_or_default(),
        },
        Some("conversation.item.input_audio_transcription.failed") => ServerEvent::Failed {
            item_id: item(),
            message: s("/error/message").unwrap_or_else(|| "transcription failed".into()),
        },
        Some("error") => ServerEvent::Error {
            code: s("/error/code"),
            message: s("/error/message").unwrap_or_else(|| "the server reported an error".into()),
        },
        _ => ServerEvent::Other,
    }
}

/// Debug log of a raw server event: type and ids only, never transcript text.
fn log_event(text: &str) {
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        let g = |p: &str| {
            v.pointer(p)
                .and_then(Value::as_str)
                .unwrap_or("-")
                .to_owned()
        };
        debug!(target: "rt_events", "<- {} item={} prev={}", g("/type"), g("/item_id"), g("/previous_item_id"));
    }
}

/// Friendly text for the statuses users actually hit; everything else passes through.
fn explain(e: ProctalError) -> ProctalError {
    match e {
        ProctalError::Provider { status: 401, .. } => ProctalError::Provider {
            status: 401,
            message: "the transcription key was rejected. Check the API key in Connection \
                      (transcription uses its own key unless it is shared)."
                .into(),
        },
        ProctalError::Provider { status: 403, .. } => ProctalError::Provider {
            status: 403,
            message: "access to realtime transcription was denied. Check that the key belongs to \
                      this resource and that network restrictions allow this device."
                .into(),
        },
        ProctalError::Provider { status: 404, .. } => ProctalError::Provider {
            status: 404,
            message: "the realtime transcription endpoint or deployment wasn't found. Check the \
                      endpoint and the transcription model name; the deployment must support the \
                      GA realtime API."
                .into(),
        },
        other => other,
    }
}

/// Errors that retrying cannot fix.
fn is_fatal(e: &ProctalError) -> bool {
    match e {
        ProctalError::Provider { status, .. } => {
            *status == 0 || ((400..500).contains(status) && *status != 408 && *status != 429)
        }
        ProctalError::InvalidEndpoint(_) | ProctalError::NotConfigured => true,
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Pipeline
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Out {
    Append(Bytes),
    Commit,
}

struct Pending {
    text: String,
    since: Instant,
}

/// Why `buffering` stopped waiting.
enum Stop {
    /// The stream was dropped.
    Abort,
    /// Cancelled, or the audio source ended.
    Finish,
}

enum End {
    Rotate,
    Lost(String),
    Finished,
    Aborted,
}

enum Ev {
    Abort,
    Cancel,
    Audio(Option<AudioFrame>),
    Msg(Option<std::result::Result<Message, WsError>>),
    Tick,
}

struct Pipeline {
    cfg: Config,
    speaker: Speaker,
    hints: Vec<String>,
    audio: BoxStream<'static, AudioFrame>,
    cancel: CancellationToken,
    abort: CancellationToken,
    tx: mpsc::Sender<TranscriptionEvent>,
    gate: SpeechGate,
    outbox: VecDeque<Out>,
    outbox_ms: u32,
    /// Appended since the last commit on the live socket; replayed after a drop.
    segment: Vec<Bytes>,
    /// Sends allowed before rotation stops sending (`None` = unlimited).
    send_limit: Option<usize>,
    awaiting_commit: u32,
    awaiting_since: Option<Instant>,
    pending: HashMap<String, Pending>,
    audio_done: bool,
    finishing: bool,
    rotating: bool,
    drain_deadline: Option<Instant>,
}

fn ms_of(b: &Bytes) -> u32 {
    (b.len() / 48) as u32
}

impl Pipeline {
    fn new(
        cfg: Config,
        speaker: Speaker,
        hints: Vec<String>,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancellationToken,
        abort: CancellationToken,
        tx: mpsc::Sender<TranscriptionEvent>,
    ) -> Self {
        // A microphone has a noise floor and room tone that loopback audio lacks; a higher gate
        // keeps them (and the hallucinated captions they provoke) from being transcribed.
        let threshold = match speaker {
            Speaker::Candidate => cfg.threshold.max(super::vad::MIC_THRESHOLD),
            Speaker::Interviewer => cfg.threshold,
        };
        let gate = SpeechGate::new(threshold);
        Self {
            cfg,
            speaker,
            hints,
            audio,
            cancel,
            abort,
            tx,
            gate,
            outbox: VecDeque::new(),
            outbox_ms: 0,
            segment: Vec::new(),
            send_limit: None,
            awaiting_commit: 0,
            awaiting_since: None,
            pending: HashMap::new(),
            audio_done: false,
            finishing: false,
            rotating: false,
            drain_deadline: None,
        }
    }

    /// Returns an owned future so no borrow of `self` (the audio stream is not `Sync`) is held
    /// across the await.
    fn emit(&self, ev: TranscriptionEvent) -> impl Future<Output = ()> + Send + 'static {
        let tx = self.tx.clone();
        let abort = self.abort.clone();
        async move {
            tokio::select! {
                _ = tx.send(ev) => {}
                _ = abort.cancelled() => {}
            }
        }
    }

    fn queue(&mut self, outs: Vec<GateOut>) {
        for o in outs {
            match o {
                GateOut::Append(b) => {
                    self.outbox_ms += ms_of(&b);
                    self.outbox.push_back(Out::Append(b));
                }
                GateOut::Commit => self.outbox.push_back(Out::Commit),
            }
        }
        // Bounded backlog while the socket is down: drop the oldest audio.
        while self.outbox_ms > self.cfg.timing.max_backlog_ms {
            match self.outbox.pop_front() {
                Some(Out::Append(b)) => self.outbox_ms -= ms_of(&b),
                Some(Out::Commit) => {}
                None => break,
            }
            if let Some(l) = self.send_limit.as_mut() {
                *l = l.saturating_sub(1);
            }
        }
    }

    fn ingest(&mut self, f: AudioFrame) {
        let outs = self.gate.push(&f);
        self.queue(outs);
    }

    fn drained(&self) -> bool {
        self.awaiting_commit == 0 && self.pending.is_empty()
    }

    fn begin_finish(&mut self) {
        if self.finishing {
            return;
        }
        self.finishing = true;
        let outs = self.gate.flush();
        self.queue(outs);
        self.drain_deadline = Some(Instant::now() + self.cfg.timing.drain);
    }

    fn backoff(&self, attempt: u32) -> Duration {
        let t = &self.cfg.timing;
        let factor = 1u32 << attempt.saturating_sub(1).min(8);
        (t.backoff_base * factor).min(t.backoff_max)
    }

    /// Emits a `Final` from accumulated partial text for items that will never complete.
    async fn abandon_items(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        let mut items: Vec<_> = pending.into_iter().collect();
        items.sort_by_key(|(_, p)| p.since);
        for (item_id, p) in items {
            if !p.text.trim().is_empty() {
                self.emit(TranscriptionEvent::Final {
                    item_id,
                    text: p.text,
                })
                .await;
            }
        }
        self.awaiting_commit = 0;
        self.awaiting_since = None;
    }

    /// Runs `fut` while still consuming audio into the backlog.
    async fn buffering<T>(&mut self, fut: impl Future<Output = T>) -> std::result::Result<T, Stop> {
        tokio::pin!(fut);
        loop {
            let ev = tokio::select! {
                biased;
                _ = self.abort.cancelled() => Ev::Abort,
                _ = self.cancel.cancelled() => Ev::Cancel,
                r = &mut fut => return Ok(r),
                f = self.audio.next(), if !self.audio_done => Ev::Audio(f),
            };
            match ev {
                Ev::Abort => return Err(Stop::Abort),
                Ev::Cancel | Ev::Audio(None) => {
                    self.audio_done = true;
                    self.finishing = true;
                    return Err(Stop::Finish);
                }
                Ev::Audio(Some(f)) => self.ingest(f),
                _ => {}
            }
        }
    }

    async fn run(mut self) {
        debug!(speaker = ?self.speaker, "realtime transcription started");
        let mut attempt = 0u32;
        loop {
            if attempt > 0 {
                self.emit(TranscriptionEvent::Reconnecting { attempt })
                    .await;
                let d = self.backoff(attempt);
                if self.buffering(tokio::time::sleep(d)).await.is_err() {
                    break;
                }
            }
            let cfg = self.cfg.clone();
            let hints = self.hints.clone();
            let connected = match self.buffering(connect(cfg, hints)).await {
                Err(_) => break,
                Ok(r) => r,
            };
            match connected {
                Ok(mut ws) => {
                    attempt = 0;
                    let end = self.session(&mut ws).await;
                    let _ = tokio::time::timeout(Duration::from_secs(1), ws.close(None)).await;
                    self.abandon_items().await;
                    match end {
                        End::Rotate => {}
                        End::Lost(why) => {
                            warn!(reason = %why, "realtime session lost");
                            if self.finishing {
                                break;
                            }
                            attempt = 1;
                        }
                        End::Finished | End::Aborted => break,
                    }
                }
                Err(e) if is_fatal(&e) => {
                    self.emit(TranscriptionEvent::Error(e)).await;
                    break;
                }
                Err(e) => {
                    attempt += 1;
                    warn!(error = %e, attempt, "realtime connect failed");
                    if attempt > self.cfg.timing.max_attempts {
                        self.emit(TranscriptionEvent::Error(e)).await;
                        break;
                    }
                }
            }
        }
        self.abandon_items().await;
        debug!("realtime transcription ended");
    }

    async fn flush_outbox(&mut self, ws: &mut WsStream) -> std::result::Result<(), String> {
        while self.send_limit != Some(0) {
            let Some(front) = self.outbox.front().cloned() else {
                break;
            };
            let text = match &front {
                Out::Append(b) => append_msg(b),
                Out::Commit => COMMIT_MSG.to_owned(),
            };
            if matches!(front, Out::Commit) {
                debug!(target: "rt_events", "-> input_audio_buffer.commit");
            }
            send_text(ws, self.cfg.timing.send_timeout, text).await?;
            self.outbox.pop_front();
            if let Some(l) = self.send_limit.as_mut() {
                *l -= 1;
            }
            match front {
                Out::Append(b) => {
                    self.outbox_ms = self.outbox_ms.saturating_sub(ms_of(&b));
                    self.segment.push(b);
                }
                Out::Commit => {
                    self.segment.clear();
                    self.awaiting_commit += 1;
                    self.awaiting_since.get_or_insert_with(Instant::now);
                }
            }
        }
        Ok(())
    }

    fn outbox_flushed(&self) -> bool {
        if self.rotating {
            self.send_limit == Some(0)
        } else {
            self.outbox.is_empty()
        }
    }

    async fn on_event(&mut self, text: &str) {
        log_event(text);
        match parse_event(text) {
            ServerEvent::Committed { item_id } => {
                self.awaiting_commit = self.awaiting_commit.saturating_sub(1);
                self.awaiting_since = (self.awaiting_commit > 0).then(Instant::now);
                if !self.pending.contains_key(&item_id) {
                    self.pending.insert(
                        item_id.clone(),
                        Pending {
                            text: String::new(),
                            since: Instant::now(),
                        },
                    );
                    // Reserves the item's place in the transcript before any text exists, so
                    // a segment that completes without deltas cannot land after a newer one.
                    self.emit(TranscriptionEvent::Partial {
                        item_id,
                        text: String::new(),
                    })
                    .await;
                }
            }
            ServerEvent::Delta { item_id, delta } => {
                if delta.is_empty() {
                    return;
                }
                let p = self
                    .pending
                    .entry(item_id.clone())
                    .or_insert_with(|| Pending {
                        text: String::new(),
                        since: Instant::now(),
                    });
                p.text.push_str(&delta);
                let text = p.text.clone();
                self.emit(TranscriptionEvent::Partial { item_id, text })
                    .await;
            }
            ServerEvent::Completed {
                item_id,
                transcript,
            } => {
                let had_partial = self
                    .pending
                    .remove(&item_id)
                    .is_some_and(|p| !p.text.is_empty());
                if had_partial || !transcript.trim().is_empty() {
                    self.emit(TranscriptionEvent::Final {
                        item_id,
                        text: transcript,
                    })
                    .await;
                }
            }
            ServerEvent::Failed { item_id, message } => {
                warn!(%message, "transcription of one segment failed");
                if let Some(p) = self.pending.remove(&item_id) {
                    if !p.text.trim().is_empty() {
                        self.emit(TranscriptionEvent::Final {
                            item_id,
                            text: p.text,
                        })
                        .await;
                    }
                }
            }
            ServerEvent::Error { code, message } => {
                // e.g. committing an empty buffer after a dropped backlog; the session lives on.
                warn!(code = code.as_deref().unwrap_or("-"), %message, "realtime server error");
            }
            ServerEvent::SessionCreated | ServerEvent::SessionUpdated | ServerEvent::Other => {}
        }
    }

    async fn session(&mut self, ws: &mut WsStream) -> End {
        let started = Instant::now();
        self.rotating = false;
        self.send_limit = None;
        // Replay the uncommitted tail of a dropped session ahead of the backlog.
        for b in std::mem::take(&mut self.segment).into_iter().rev() {
            self.outbox_ms += ms_of(&b);
            self.outbox.push_front(Out::Append(b));
        }
        let t = self.cfg.timing.clone();
        let mut tick = tokio::time::interval(t.tick);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_ping = Instant::now();
        loop {
            if let Err(why) = self.flush_outbox(ws).await {
                return End::Lost(why);
            }
            if (self.finishing || self.rotating) && self.outbox_flushed() {
                let timed_out = self.drain_deadline.is_some_and(|d| Instant::now() >= d);
                if self.drained() || timed_out {
                    return if self.finishing {
                        End::Finished
                    } else {
                        End::Rotate
                    };
                }
            }
            let ev = tokio::select! {
                biased;
                _ = self.abort.cancelled() => Ev::Abort,
                _ = self.cancel.cancelled(), if !self.finishing => Ev::Cancel,
                f = self.audio.next(), if !self.audio_done && !self.finishing => Ev::Audio(f),
                m = ws.next() => Ev::Msg(m),
                _ = tick.tick() => Ev::Tick,
            };
            match ev {
                Ev::Abort => return End::Aborted,
                Ev::Cancel => self.begin_finish(),
                Ev::Audio(Some(f)) => self.ingest(f),
                Ev::Audio(None) => {
                    self.audio_done = true;
                    self.begin_finish();
                }
                Ev::Msg(Some(Ok(Message::Text(text)))) => self.on_event(text.as_str()).await,
                Ev::Msg(Some(Ok(Message::Close(_)))) | Ev::Msg(None) => {
                    return End::Lost("the server closed the connection".into())
                }
                Ev::Msg(Some(Ok(_))) => {}
                Ev::Msg(Some(Err(e))) => return End::Lost(e.to_string()),
                Ev::Tick => {
                    let now = Instant::now();
                    if now.duration_since(last_ping) >= t.ping_every {
                        last_ping = now;
                        let ping = ws.send(Message::Ping(Default::default()));
                        match tokio::time::timeout(t.send_timeout, ping).await {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => return End::Lost(e.to_string()),
                            Err(_) => return End::Lost("the connection stopped responding".into()),
                        }
                    }
                    // Give up on items that never complete.
                    let stale: Vec<String> = self
                        .pending
                        .iter()
                        .filter(|(_, p)| now.duration_since(p.since) > t.item_timeout)
                        .map(|(k, _)| k.clone())
                        .collect();
                    for id in stale {
                        if let Some(p) = self.pending.remove(&id) {
                            if !p.text.trim().is_empty() {
                                self.emit(TranscriptionEvent::Final {
                                    item_id: id,
                                    text: p.text,
                                })
                                .await;
                            }
                        }
                    }
                    if self
                        .awaiting_since
                        .is_some_and(|s| now.duration_since(s) > t.item_timeout)
                    {
                        return End::Lost("the server stopped acknowledging audio".into());
                    }
                    // Rotate before the session limit, at a pause if there is one.
                    let age = now.duration_since(started);
                    if !self.finishing
                        && !self.rotating
                        && age >= t.rotate_after
                        && (!self.gate.is_active() || age >= t.rotate_after + t.rotate_grace)
                    {
                        debug!("rotating realtime session");
                        self.rotating = true;
                        let outs = self.gate.flush();
                        self.queue(outs);
                        self.send_limit = Some(self.outbox.len());
                        self.drain_deadline = Some(now + t.drain);
                    }
                }
            }
        }
    }
}

async fn send_text(
    ws: &mut WsStream,
    limit: Duration,
    text: String,
) -> std::result::Result<(), String> {
    match tokio::time::timeout(limit, ws.send(Message::text(text))).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("sending audio timed out".into()),
    }
}

/// Opens the socket, sends the session update and waits for `session.updated`.
async fn connect(cfg: Config, hints: Vec<String>) -> Result<WsStream> {
    let req = auth_request(&cfg.url, cfg.kind, cfg.key.expose())?;
    let run = async {
        let mut ws = open_socket(req, cfg.timing.connect_try)
            .await
            .map_err(explain)?;
        let update = session_update(cfg.kind, &cfg.model, &cfg.language, &hints, cfg.math);
        ws.send(Message::text(update))
            .await
            .map_err(|e| ProctalError::Network(e.to_string()))?;
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(t))) => match parse_event(t.as_str()) {
                    ServerEvent::SessionUpdated => return Ok(ws),
                    ServerEvent::Error { message, .. } => {
                        return Err(ProctalError::Provider {
                            status: 0,
                            message: format!(
                            "the transcription session was rejected: {message}. Check the model \
                                 name and that the deployment supports realtime transcription."
                        ),
                        })
                    }
                    _ => {}
                },
                Some(Ok(Message::Close(_))) | None => {
                    return Err(ProctalError::Network(
                        "the server closed the connection during setup".into(),
                    ))
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(map_ws_err(e)),
            }
        }
    };
    match tokio::time::timeout(cfg.timing.handshake, run).await {
        Ok(r) => r,
        Err(_) => Err(ProctalError::Network(
            "the transcription session did not start within 15 s".into(),
        )),
    }
}

#[cfg(test)]
#[path = "realtime_tests.rs"]
mod tests;
