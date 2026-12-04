//! Fakes and a harness shared by the engine integration tests.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use futures::stream::{self, BoxStream};
use futures::StreamExt;
use proctal_core::engine::Engine;
use proctal_core::*;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

// ------------------------------------------------------------------ audio

#[derive(Clone)]
pub struct AudioCfg {
    pub open_delay_ms: u64,
    pub frames: usize,
    pub gap_ms: u64,
    pub rms: f32,
    pub fail_interviewer: bool,
}

impl Default for AudioCfg {
    fn default() -> Self {
        Self {
            open_delay_ms: 0,
            frames: 0,
            gap_ms: 0,
            rms: 0.3,
            fail_interviewer: false,
        }
    }
}

pub struct FakeAudio {
    pub cfg: AudioCfg,
    pub opened: Mutex<Vec<(Speaker, Option<String>)>>,
}

#[async_trait]
impl AudioSourceFactory for FakeAudio {
    fn list_devices(&self, _: Speaker) -> Result<Vec<AudioDevice>> {
        Ok(vec![])
    }

    async fn open(
        &self,
        speaker: Speaker,
        device: Option<String>,
    ) -> Result<BoxStream<'static, AudioFrame>> {
        self.opened.lock().unwrap().push((speaker, device));
        if self.cfg.open_delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(self.cfg.open_delay_ms)).await;
        }
        if self.cfg.fail_interviewer && speaker == Speaker::Interviewer {
            return Err(ProctalError::PermissionDenied(Permission::SystemAudio));
        }
        let (frames, gap, rms) = (self.cfg.frames, self.cfg.gap_ms, self.cfg.rms);
        Ok(stream::unfold(0usize, move |i| async move {
            if i >= frames {
                return std::future::pending::<Option<(AudioFrame, usize)>>().await;
            }
            if gap > 0 {
                tokio::time::sleep(Duration::from_millis(gap)).await;
            }
            Some((
                AudioFrame {
                    speaker,
                    pcm16: Bytes::from_static(&[0; 4]),
                    rms,
                },
                i + 1,
            ))
        })
        .boxed())
    }
}

// ------------------------------------------------------------------ transcription

type Rx = mpsc::UnboundedReceiver<TranscriptionEvent>;

pub struct FakeTranscription {
    senders: HashMap<Speaker, mpsc::UnboundedSender<TranscriptionEvent>>,
    receivers: HashMap<Speaker, Arc<tokio::sync::Mutex<Rx>>>,
    pub hints: Mutex<Vec<(Speaker, Vec<String>)>>,
}

impl FakeTranscription {
    fn new() -> Self {
        let mut senders = HashMap::new();
        let mut receivers = HashMap::new();
        for s in [Speaker::Interviewer, Speaker::Candidate] {
            let (tx, rx) = mpsc::unbounded_channel();
            senders.insert(s, tx);
            receivers.insert(s, Arc::new(tokio::sync::Mutex::new(rx)));
        }
        Self {
            senders,
            receivers,
            hints: Mutex::new(vec![]),
        }
    }

    pub fn send(&self, s: Speaker, e: TranscriptionEvent) {
        self.senders[&s].send(e).unwrap();
    }

    pub fn partial(&self, s: Speaker, id: &str, text: &str) {
        self.send(
            s,
            TranscriptionEvent::Partial {
                item_id: id.into(),
                text: text.into(),
            },
        );
    }

    pub fn final_(&self, s: Speaker, id: &str, text: &str) {
        self.send(
            s,
            TranscriptionEvent::Final {
                item_id: id.into(),
                text: text.into(),
            },
        );
    }
}

struct RunState {
    rx: Arc<tokio::sync::Mutex<Rx>>,
    guard: Option<tokio::sync::OwnedMutexGuard<Rx>>,
    audio: BoxStream<'static, AudioFrame>,
    audio_done: bool,
    cancel: CancellationToken,
    draining: bool,
}

impl TranscriptionProvider for FakeTranscription {
    fn run(
        &self,
        speaker: Speaker,
        hints: Vec<String>,
        audio: BoxStream<'static, AudioFrame>,
        cancel: CancellationToken,
    ) -> BoxStream<'static, TranscriptionEvent> {
        self.hints.lock().unwrap().push((speaker, hints));
        let st = RunState {
            rx: self.receivers[&speaker].clone(),
            guard: None,
            audio,
            audio_done: false,
            cancel,
            draining: false,
        };
        // Pushes events from the test, polls the audio so levels flow, and on cancel
        // flushes whatever is already queued (like a real final flush) before ending.
        stream::unfold(st, |mut st| async move {
            if st.guard.is_none() {
                st.guard = Some(st.rx.clone().lock_owned().await);
            }
            loop {
                if st.draining {
                    let e = st.guard.as_mut().unwrap().try_recv().ok()?;
                    return Some((e, st));
                }
                tokio::select! {
                    _ = st.cancel.cancelled() => st.draining = true,
                    a = st.audio.next(), if !st.audio_done => {
                        if a.is_none() { st.audio_done = true; }
                    }
                    e = st.guard.as_mut().unwrap().recv() => {
                        let e = e?;
                        return Some((e, st));
                    }
                }
            }
        })
        .boxed()
    }
}

// ------------------------------------------------------------------ answers

#[derive(Clone, Debug)]
pub enum Step {
    Delta(String),
    Wait(u64),
    Fail(ProctalError),
    Hang,
    Done,
}

pub fn text(s: &str) -> Vec<Step> {
    vec![Step::Delta(s.into()), Step::Done]
}

pub struct FakeAnswers {
    scripts: Mutex<VecDeque<Vec<Step>>>,
    pub requests: Mutex<Vec<AnswerRequest>>,
}

impl FakeAnswers {
    pub fn push(&self, script: Vec<Step>) {
        self.scripts.lock().unwrap().push_back(script);
    }
    pub fn request(&self, i: usize) -> AnswerRequest {
        self.requests.lock().unwrap()[i].clone()
    }
    pub fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

impl AnswerProvider for FakeAnswers {
    fn stream(
        &self,
        req: AnswerRequest,
        _cancel: CancellationToken,
    ) -> BoxStream<'static, Result<AnswerEvent>> {
        self.requests.lock().unwrap().push(req);
        let script = self
            .scripts
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| text("ok"));
        stream::unfold(script.into_iter(), |mut it| async move {
            loop {
                match it.next()? {
                    Step::Wait(ms) => tokio::time::sleep(Duration::from_millis(ms)).await,
                    Step::Delta(t) => return Some((Ok(AnswerEvent::Delta(t)), it)),
                    Step::Fail(e) => return Some((Err(e), it)),
                    Step::Hang => return std::future::pending().await,
                    Step::Done => {
                        return Some((
                            Ok(AnswerEvent::Done {
                                usage: None,
                                tier: Some("default".into()),
                            }),
                            it,
                        ))
                    }
                }
            }
        })
        .boxed()
    }
}

struct Factory {
    answers: Arc<FakeAnswers>,
    trans: Arc<FakeTranscription>,
}

impl ProviderFactory for Factory {
    fn answer(&self, _: &AppPreferences) -> Result<Arc<dyn AnswerProvider>> {
        Ok(self.answers.clone())
    }
    fn transcription(&self, _: &AppPreferences) -> Result<Arc<dyn TranscriptionProvider>> {
        Ok(self.trans.clone())
    }
}

#[derive(Default)]
pub struct MemHistory {
    pub entries: Mutex<Vec<HistoryEntry>>,
}

impl HistorySink for MemHistory {
    fn append(&self, e: &HistoryEntry) -> Result<()> {
        self.entries.lock().unwrap().push(e.clone());
        Ok(())
    }
}

// ------------------------------------------------------------------ harness

pub struct H {
    pub engine: Engine,
    pub out: EngineOutputs,
    pub prefs: watch::Sender<AppPreferences>,
    pub docs: watch::Sender<Vec<ContextDocument>>,
    pub audio: Arc<FakeAudio>,
    pub trans: Arc<FakeTranscription>,
    pub answers: Arc<FakeAnswers>,
    pub history: Arc<MemHistory>,
    pub log: Arc<Mutex<Vec<SessionPhase>>>,
    cursor: usize,
}

pub fn base_prefs() -> AppPreferences {
    AppPreferences {
        answer_model: "fast".into(),
        suggest_follow_ups: false,
        practice_follow_ups: false,
        ..AppPreferences::default()
    }
}

impl H {
    pub fn new() -> Self {
        Self::with(AudioCfg::default(), base_prefs())
    }

    pub fn with(cfg: AudioCfg, prefs: AppPreferences) -> Self {
        let audio = Arc::new(FakeAudio {
            cfg,
            opened: Mutex::new(vec![]),
        });
        let trans = Arc::new(FakeTranscription::new());
        let answers = Arc::new(FakeAnswers {
            scripts: Mutex::new(VecDeque::new()),
            requests: Mutex::new(vec![]),
        });
        let history = Arc::new(MemHistory::default());
        let (prefs_tx, prefs_rx) = watch::channel(prefs);
        let (docs_tx, docs_rx) = watch::channel(vec![]);
        let (engine, out) = Engine::new(EngineDeps {
            audio: audio.clone(),
            providers: Arc::new(Factory {
                answers: answers.clone(),
                trans: trans.clone(),
            }),
            history: history.clone(),
            prefs: prefs_rx,
            documents: docs_rx,
        });
        let log = Arc::new(Mutex::new(vec![SessionPhase::Idle]));
        let mut rx = out.phase.clone();
        rx.borrow_and_update();
        let l = log.clone();
        tokio::spawn(async move {
            loop {
                if rx.changed().await.is_err() {
                    break;
                }
                l.lock().unwrap().push(*rx.borrow_and_update());
            }
        });
        Self {
            engine,
            out,
            prefs: prefs_tx,
            docs: docs_tx,
            audio,
            trans,
            answers,
            history,
            log,
            cursor: 1,
        }
    }

    pub fn act(&self, a: UserAction) {
        self.engine.perform(a);
    }

    pub fn set_prefs(&self, f: impl FnOnce(&mut AppPreferences)) {
        self.prefs.send_modify(f);
    }

    pub fn phase(&self) -> SessionPhase {
        *self.out.phase.borrow()
    }

    /// Waits until the phase `p` has been entered since the last matched wait (transient
    /// phases can't be missed because every change is logged by an observer task).
    pub async fn wait_phase(&mut self, p: SessionPhase) {
        for _ in 0..3000 {
            {
                let log = self.log.lock().unwrap();
                if let Some(i) = log.iter().skip(self.cursor).position(|x| *x == p) {
                    self.cursor += i + 1;
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!(
            "timed out waiting for {p:?}; saw {:?}",
            self.log.lock().unwrap()
        );
    }

    pub async fn next_event(&mut self) -> EngineEvent {
        tokio::time::timeout(Duration::from_secs(30), self.out.events.recv())
            .await
            .expect("timed out waiting for an event")
            .expect("event channel closed")
    }

    /// Collects events up to and including the first one matching `pred`.
    pub async fn until(&mut self, pred: impl Fn(&EngineEvent) -> bool) -> Vec<EngineEvent> {
        let mut v = vec![];
        loop {
            let e = self.next_event().await;
            let hit = pred(&e);
            v.push(e);
            if hit {
                return v;
            }
        }
    }

    pub fn drain(&mut self) -> Vec<EngineEvent> {
        let mut v = vec![];
        while let Ok(e) = self.out.events.try_recv() {
            v.push(e);
        }
        v
    }

    /// Lets spawned tasks run (virtual time).
    pub async fn settle(&self, ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    pub async fn start_listening(&mut self) {
        self.act(UserAction::ToggleListening);
        self.wait_phase(SessionPhase::Listening).await;
    }
}

pub fn is_done(e: &EngineEvent) -> bool {
    matches!(e, EngineEvent::Answer(AnswerChunk::Done { .. }))
}

pub fn answer_text(events: &[EngineEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Answer(AnswerChunk::Delta { text, .. }) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}
