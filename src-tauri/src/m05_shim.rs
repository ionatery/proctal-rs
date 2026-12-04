//! TEMPORARY M0.5 SHIM: delete at M2, when `proctal_core::engine::Engine` replaces it.
//!
//! Stands in for the engine so the walking skeleton can prove: a streamed Responses answer
//! (typed question only), coalesced every 30 ms into `AnswerChunk`s, and mic/system-audio
//! levels at <= 20 Hz while "listening". Everything else in `UserAction` is ignored.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use proctal_core::{
    AnswerChunk, AnswerEvent, AnswerRequest, AppPreferences, AudioFrame, ChatMessage, EngineEvent,
    Levels, ProctalError, ProviderFactory, Role, SessionPhase, Speaker, UserAction,
};
use proctal_platform::Platform;
use tokio::sync::{broadcast, watch};
use tokio_util::sync::CancellationToken;

const INSTRUCTIONS: &str = "You are Proctal, helping a candidate in a mock interview. \
Answer the question directly in clear Markdown. Be concise and concrete.";

/// A running task's id (to tell it from a newer replacement) and its cancel token.
type Slot = Option<(u64, CancellationToken)>;

#[derive(Default)]
struct Flags {
    listening: Slot,
    answering: Slot,
}

struct Inner {
    platform: Platform,
    factory: Arc<dyn ProviderFactory>,
    prefs: Mutex<AppPreferences>,
    flags: Mutex<Flags>,
    phase: watch::Sender<SessionPhase>,
    levels: watch::Sender<Levels>,
    events: broadcast::Sender<EngineEvent>,
    next_id: AtomicU64,
}

#[derive(Clone)]
pub struct Shim(Arc<Inner>);

impl Inner {
    fn emit(&self, e: EngineEvent) {
        let _ = self.events.send(e);
    }

    fn refresh_phase(&self) {
        let f = self.flags.lock().unwrap();
        let p = if f.answering.is_some() {
            SessionPhase::Answering
        } else if f.listening.is_some() {
            SessionPhase::Listening
        } else {
            SessionPhase::Idle
        };
        self.phase.send_replace(p);
    }
}

impl Shim {
    pub fn new(platform: Platform, factory: Arc<dyn ProviderFactory>, prefs: AppPreferences) -> Self {
        Self(Arc::new(Inner {
            platform,
            factory,
            prefs: Mutex::new(prefs),
            flags: Mutex::default(),
            phase: watch::channel(SessionPhase::Idle).0,
            levels: watch::channel(Levels::default()).0,
            events: broadcast::channel(256).0,
            next_id: AtomicU64::new(1),
        }))
    }

    pub fn set_prefs(&self, p: AppPreferences) {
        *self.0.prefs.lock().unwrap() = p;
    }
    pub fn events(&self) -> broadcast::Receiver<EngineEvent> {
        self.0.events.subscribe()
    }
    pub fn phase(&self) -> watch::Receiver<SessionPhase> {
        self.0.phase.subscribe()
    }
    pub fn levels(&self) -> watch::Receiver<Levels> {
        self.0.levels.subscribe()
    }
    pub fn emit(&self, e: EngineEvent) {
        self.0.emit(e);
    }

    pub fn perform(&self, action: UserAction) {
        match action {
            UserAction::ToggleListening => self.toggle_listening(),
            UserAction::Answer { typed } => self.answer(typed),
            UserAction::Cancel => {
                let t = self.0.flags.lock().unwrap().answering.take();
                if let Some((_, t)) = t {
                    t.cancel();
                }
                self.0.refresh_phase();
            }
            other => tracing::debug!(?other, "action not handled by the M0.5 shim"),
        }
    }

    fn toggle_listening(&self) {
        let old = self.0.flags.lock().unwrap().listening.take();
        if let Some((_, t)) = old {
            t.cancel();
            self.0.levels.send_replace(Levels::default());
            self.0.refresh_phase();
            return;
        }
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        let token = CancellationToken::new();
        self.0.flags.lock().unwrap().listening = Some((id, token.clone()));
        self.0.refresh_phase();
        let inner = self.0.clone();
        tauri::async_runtime::spawn(async move {
            run_levels(&inner, &token).await;
            // Ended by itself (device error or no sources): drop back to Idle.
            {
                let mut f = inner.flags.lock().unwrap();
                if f.listening.as_ref().is_some_and(|(i, _)| *i == id) {
                    f.listening = None;
                }
            }
            inner.refresh_phase();
        });
    }

    fn answer(&self, typed: Option<String>) {
        let inner = self.0.clone();
        let id = inner.next_id.fetch_add(1, Ordering::Relaxed);
        let Some(question) = typed.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()) else {
            inner.emit(EngineEvent::Answer(AnswerChunk::Failed {
                answer_id: id,
                message: "Type a question first. Answering from the transcript arrives in M1.".into(),
            }));
            return;
        };
        let prefs = inner.prefs.lock().unwrap().clone();
        let provider = match inner.factory.answer(&prefs) {
            Ok(p) => p,
            Err(e) => {
                inner.emit(EngineEvent::Error(e));
                return;
            }
        };
        let token = CancellationToken::new();
        let prev = inner.flags.lock().unwrap().answering.replace((id, token.clone()));
        if let Some((_, p)) = prev {
            p.cancel();
        }
        inner.refresh_phase();
        tauri::async_runtime::spawn(async move {
            inner.emit(EngineEvent::Answer(AnswerChunk::Start {
                answer_id: id,
                question: question.clone(),
            }));
            let req = AnswerRequest {
                model: prefs.answer_model.clone(),
                reasoning: prefs.reasoning,
                instructions: INSTRUCTIONS.into(),
                messages: vec![ChatMessage { role: Role::User, text: question }],
                images: vec![],
                json_schema: None,
            };
            let mut stream = provider.stream(req, token.clone());
            let mut buf = String::new();
            let mut tick = tokio::time::interval(Duration::from_millis(30));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let done = |usage, tier| AnswerChunk::Done { answer_id: id, usage, tier };
            let last = loop {
                tokio::select! {
                    _ = token.cancelled() => break done(None, None),
                    _ = tick.tick() => flush(&inner, id, &mut buf),
                    item = stream.next() => match item {
                        Some(Ok(AnswerEvent::Delta(t))) => buf.push_str(&t),
                        Some(Ok(AnswerEvent::Done { usage, tier })) => break done(usage, tier),
                        Some(Err(ProctalError::Cancelled)) | None => break done(None, None),
                        Some(Err(e)) => break AnswerChunk::Failed { answer_id: id, message: e.to_string() },
                    },
                }
            };
            flush(&inner, id, &mut buf);
            inner.emit(EngineEvent::Answer(last));
            {
                let mut f = inner.flags.lock().unwrap();
                if f.answering.as_ref().is_some_and(|(i, _)| *i == id) {
                    f.answering = None;
                }
            }
            inner.refresh_phase();
        });
    }
}

fn flush(inner: &Inner, id: u64, buf: &mut String) {
    if !buf.is_empty() {
        inner.emit(EngineEvent::Answer(AnswerChunk::Delta { answer_id: id, text: std::mem::take(buf) }));
    }
}

/// Reads both audio sources and publishes levels at 20 Hz until cancelled.
async fn run_levels(inner: &Inner, cancel: &CancellationToken) {
    let (mic_enabled, out_dev, in_dev) = {
        let p = inner.prefs.lock().unwrap();
        (p.mic_enabled, p.output_device.clone(), p.input_device.clone())
    };
    let mut streams = futures::stream::SelectAll::new();
    let mut sources = vec![(Speaker::Interviewer, out_dev)];
    if mic_enabled {
        sources.push((Speaker::Candidate, in_dev));
    }
    for (sp, dev) in sources {
        match inner.platform.audio.open(sp, dev).await {
            Ok(s) => streams.push(s),
            Err(e) => inner.emit(EngineEvent::Error(e)),
        }
    }
    if streams.is_empty() {
        return;
    }
    let mut cur = Levels::default();
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = tick.tick() => { inner.levels.send_replace(cur); }
            f = streams.next() => match f {
                Some(AudioFrame { speaker, rms, .. }) => match speaker {
                    Speaker::Interviewer => cur.interviewer = rms.clamp(0.0, 1.0),
                    Speaker::Candidate => cur.candidate = rms.clamp(0.0, 1.0),
                },
                None => break,
            }
        }
    }
    // Dropping `streams` stops capture.
    inner.levels.send_replace(Levels::default());
}
