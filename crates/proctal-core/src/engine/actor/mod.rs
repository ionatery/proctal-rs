//! The engine actor: all session state lives here, on one task.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::prompt::practice::{self, ANSWER_SECONDS};
use crate::prompt::suggestions;
use crate::prompt::{
    build_instructions, build_user_message, keyword_hints, route, ContextRetriever, PromptMode,
};
use crate::transcript::{Conversation, QuestionAssembler, TranscriptBuffer};
use crate::{
    AnswerChunk, AnswerEvent, AnswerProvider, AnswerRequest, AppPreferences, Attachment,
    AttachmentThumb, AudioFrame, AudioSourceFactory, CaptionTurn, ChatMessage, ContextDocument,
    EngineDeps, EngineEvent, HistoryEntry, HistoryKind, HistorySink, Levels, PracticeEvent,
    PracticeFeedback, PracticeQuestion, PracticeStep, ProctalError, ProviderFactory, Result, Role,
    SessionPhase, Speaker, TranscriptionEvent, UserAction,
};

use super::images;

mod answer;
mod listen;
mod practice_mode;

/// Answer deltas are coalesced into one chunk per this many milliseconds.
pub const STREAM_COALESCE_MS: u64 = 30;
/// Level updates are published at most this often (20 Hz).
pub const LEVEL_INTERVAL_MS: u64 = 50;
/// Interviewer frames (100 ms each) of pure silence before warning about system audio.
const SILENT_FRAMES: u32 = 50;
/// A frame quieter than this counts as silence.
const SILENCE_RMS: f32 = 1e-4;
/// How long to wait for the transcriber's final flush after the candidate submits.
const FLUSH_GRACE_MS: u64 = 1500;
const RECENT_CAPTION_TURNS: usize = 30;

pub(crate) enum Msg {
    Action(UserAction),
    Level {
        gen: u64,
        speaker: Speaker,
        rms: f32,
    },
    Transcript {
        gen: u64,
        speaker: Speaker,
        event: TranscriptionEvent,
    },
    SpeakerReady {
        gen: u64,
    },
    SpeakerEnded {
        gen: u64,
        speaker: Speaker,
        error: Option<ProctalError>,
    },
    SilentSystem {
        gen: u64,
    },
    AnswerFinished {
        id: u64,
        result: Result<String>,
    },
    ImageReady {
        epoch: u64,
        seq: u64,
        result: Result<(Attachment, AttachmentThumb)>,
    },
    QuestionsReady {
        gen: u64,
        result: Result<Vec<PracticeQuestion>>,
    },
    Scored {
        gen: u64,
        result: Result<(PracticeFeedback, Option<String>)>,
    },
    Tick {
        gen: u64,
        remaining: u16,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Live,
    Practice,
}

struct Session {
    gen: u64,
    cancel: CancellationToken,
    live: HashSet<Speaker>,
    ready: bool,
    purpose: Purpose,
    /// The interviewer stream was silent for `SILENT_FRAMES` frames.
    silent: bool,
    /// A non-silent interviewer frame has been seen in this session.
    heard: bool,
}

struct InFlight {
    id: u64,
    cancel: CancellationToken,
    question: String,
}

struct Practice {
    questions: Vec<PracticeQuestion>,
    current: usize,
    step: PracticeStep,
    gen: u64,
    cancel: CancellationToken,
    turns: Vec<(u64, String)>,
    flush_deadline: Option<Instant>,
    /// The interviewer's follow-up to the answer just scored; asked on `NextQuestion`.
    follow_up: Option<String>,
}

impl Practice {
    fn answer_text(&self) -> String {
        self.turns
            .iter()
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>()
            .join(" ")
            .trim()
            .to_string()
    }
}

/// An answer waiting for screenshots that are still being decoded.
enum Deferred {
    /// The Answer action, with its typed question if any.
    Answer(Option<String>),
    /// "Answer from images": the screenshots only.
    ImagesOnly,
}

pub(crate) struct Actor {
    audio: Arc<dyn AudioSourceFactory>,
    providers: Arc<dyn ProviderFactory>,
    history: Arc<dyn HistorySink>,
    prefs: watch::Receiver<AppPreferences>,
    documents: watch::Receiver<Vec<ContextDocument>>,
    tx: mpsc::UnboundedSender<Msg>,
    events: mpsc::Sender<EngineEvent>,
    phase_tx: watch::Sender<SessionPhase>,
    levels_tx: watch::Sender<Levels>,
    root: CancellationToken,
    base: Instant,

    listen: Option<Session>,
    /// Generations of stopped live sessions whose flushed final texts may still arrive.
    retired: Vec<u64>,
    next_gen: u64,
    answer: Option<InFlight>,
    next_answer_id: u64,
    buffer: TranscriptBuffer,
    assembler: QuestionAssembler,
    last_question: Option<String>,
    conversation: Conversation,
    last_answer: Option<String>,
    /// Attached images in the order the user added them (`seq` is the add order).
    images: Vec<(u64, Attachment, AttachmentThumb)>,
    next_image_seq: u64,
    /// Images still being processed; they count toward the cap.
    pending_images: usize,
    /// Cancels the follow-up suggestions of the previous answer.
    suggest_cancel: Option<CancellationToken>,
    /// Bumped by `ClearImages`; an `ImageReady` from an earlier epoch is dropped.
    image_epoch: u64,
    /// An image was added since the last answer started (counts from `AddImage`, not decode).
    new_image: bool,
    /// A spoken question was finalised since the last answer started.
    spoken_since_answer: bool,
    /// An answer requested while images were still decoding.
    deferred_answer: Option<Deferred>,
    practice: Option<Practice>,
    levels: Levels,
    last_level_emit: Option<Instant>,
}

fn wall_ms() -> i64 {
    crate::store::now_ms()
}

impl Actor {
    pub(crate) fn new(
        deps: EngineDeps,
        tx: mpsc::UnboundedSender<Msg>,
        events: mpsc::Sender<EngineEvent>,
        phase_tx: watch::Sender<SessionPhase>,
        levels_tx: watch::Sender<Levels>,
        root: CancellationToken,
    ) -> Self {
        Self {
            audio: deps.audio,
            providers: deps.providers,
            history: deps.history,
            prefs: deps.prefs,
            documents: deps.documents,
            tx,
            events,
            phase_tx,
            levels_tx,
            root,
            base: Instant::now(),
            listen: None,
            retired: Vec::new(),
            next_gen: 0,
            answer: None,
            next_answer_id: 1,
            buffer: TranscriptBuffer::new(),
            assembler: QuestionAssembler::new(),
            last_question: None,
            conversation: Conversation::new(),
            last_answer: None,
            images: Vec::new(),
            next_image_seq: 0,
            pending_images: 0,
            suggest_cancel: None,
            image_epoch: 0,
            new_image: false,
            spoken_since_answer: false,
            deferred_answer: None,
            practice: None,
            levels: Levels::default(),
            last_level_emit: None,
        }
    }

    pub(crate) async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Msg>) {
        loop {
            let deadline = self.next_deadline();
            tokio::select! {
                biased;
                _ = self.root.cancelled() => break,
                msg = rx.recv() => match msg {
                    Some(m) => self.handle(m),
                    None => break,
                },
                _ = async {
                    match deadline {
                        Some(d) => tokio::time::sleep_until(d).await,
                        None => std::future::pending::<()>().await,
                    }
                } => self.on_timer(),
            }
        }
        self.root.cancel();
        self.phase_tx.send_replace(SessionPhase::Idle);
        self.levels_tx.send_replace(Levels::default());
    }

    // ------------------------------------------------------------------ helpers

    fn prefs(&self) -> AppPreferences {
        self.prefs.borrow().clone()
    }

    fn docs(&self) -> Vec<ContextDocument> {
        self.documents.borrow().clone()
    }

    /// One policy for the UI channel: only high-rate, self-healing events (partial captions,
    /// the countdown, reconnect notices) are dropped when it is full; anything else waits for
    /// room in a task that gives up on shutdown.
    fn emit(&self, ev: EngineEvent) {
        match self.events.try_send(ev) {
            Ok(()) | Err(TrySendError::Closed(_)) => {}
            Err(TrySendError::Full(ev)) => {
                if is_droppable(&ev) {
                    tracing::warn!("event channel full; dropped a transient event");
                    return;
                }
                tracing::warn!("event channel full; delaying an event");
                let (events, root) = (self.events.clone(), self.root.clone());
                tokio::spawn(async move {
                    tokio::select! {
                        _ = root.cancelled() => {}
                        _ = events.send(ev) => {}
                    }
                });
            }
        }
    }

    /// A fresh generation: unique across sessions and practice steps, so a late message from
    /// cancelled work can never match the work that replaced it.
    fn new_gen(&mut self) -> u64 {
        self.next_gen += 1;
        self.next_gen
    }

    fn emit_error(&self, e: ProctalError) {
        self.emit(EngineEvent::Error(e));
    }

    fn mono_ms(&self) -> u64 {
        self.base.elapsed().as_millis() as u64
    }

    fn refresh_phase(&self) {
        let p = if let Some(pr) = &self.practice {
            SessionPhase::Practice(pr.step)
        } else if self.answer.is_some() {
            SessionPhase::Answering
        } else if let Some(s) = &self.listen {
            if s.ready {
                SessionPhase::Listening
            } else {
                SessionPhase::Connecting
            }
        } else {
            SessionPhase::Idle
        };
        self.phase_tx.send_if_modified(|c| {
            if *c != p {
                *c = p;
                true
            } else {
                false
            }
        });
    }

    fn next_deadline(&self) -> Option<Instant> {
        let mut d: Option<Instant> = None;
        if self.practice.is_none()
            && self
                .listen
                .as_ref()
                .is_some_and(|s| s.purpose == Purpose::Live)
        {
            if let Some(ms) = self.assembler.ready_at_ms() {
                d = Some(self.base + Duration::from_millis(ms));
            }
        }
        if let Some(f) = self.practice.as_ref().and_then(|p| p.flush_deadline) {
            d = Some(d.map_or(f, |x| x.min(f)));
        }
        d
    }

    // ------------------------------------------------------------------ dispatch

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Action(a) => self.action(a),
            Msg::Level { gen, speaker, rms } => self.on_level(gen, speaker, rms),
            Msg::Transcript {
                gen,
                speaker,
                event,
            } => self.on_transcript(gen, speaker, event),
            Msg::SpeakerReady { gen } => {
                if let Some(s) = self.listen.as_mut().filter(|s| s.gen == gen) {
                    s.ready = true;
                    self.refresh_phase();
                }
            }
            Msg::SpeakerEnded {
                gen,
                speaker,
                error,
            } => self.on_speaker_ended(gen, speaker, error),
            Msg::SilentSystem { gen } => {
                if let Some(s) = self.listen.as_mut().filter(|s| s.gen == gen) {
                    s.silent = true;
                }
            }
            Msg::AnswerFinished { id, result } => self.on_answer_finished(id, result),
            Msg::ImageReady { epoch, .. } if epoch != self.image_epoch => {}
            Msg::ImageReady { seq, result, .. } => {
                self.pending_images = self.pending_images.saturating_sub(1);
                match result {
                    Ok((a, t)) => {
                        // Processing finishes out of order; keep the order the user added them in.
                        let at = self.images.partition_point(|(s, ..)| *s < seq);
                        self.images.insert(at, (seq, a, t));
                        self.emit_images();
                    }
                    Err(e) => self.emit_error(e),
                }
                if self.pending_images == 0 {
                    if let Some(deferred) = self.deferred_answer.take() {
                        if self.practice.is_none() {
                            match deferred {
                                Deferred::Answer(typed) => self.answer_now(typed),
                                Deferred::ImagesOnly => self.answer_images_only(),
                            }
                        }
                    }
                }
            }
            Msg::QuestionsReady { gen, result } => self.on_questions(gen, result),
            Msg::Scored { gen, result } => self.on_scored(gen, result),
            Msg::Tick { gen, remaining } => {
                if self
                    .practice
                    .as_ref()
                    .is_some_and(|p| p.gen == gen && p.step == PracticeStep::Answering)
                {
                    self.emit(EngineEvent::Practice(PracticeEvent::Timer {
                        remaining_s: remaining,
                    }));
                }
            }
        }
    }

    fn action(&mut self, action: UserAction) {
        match action {
            UserAction::ToggleListening => {
                if self.practice.is_some() {
                    return;
                }
                if self.listen.is_some() {
                    self.stop_listening();
                } else {
                    self.start_listening();
                }
            }
            UserAction::Answer { typed } => {
                if self.practice.is_some() {
                    return;
                }
                let typed = typed
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty());
                if self.pending_images > 0 {
                    // A screenshot is still being decoded: answer once it lands so it rides along.
                    self.deferred_answer = Some(Deferred::Answer(typed));
                    return;
                }
                self.answer_now(typed);
            }
            UserAction::AnswerImages => {
                if self.practice.is_some() {
                    return;
                }
                if self.images.is_empty() && self.pending_images == 0 {
                    self.emit_error(ProctalError::Unsupported("Add an image first".into()));
                    return;
                }
                if self.pending_images > 0 {
                    self.deferred_answer = Some(Deferred::ImagesOnly);
                    return;
                }
                self.answer_images_only();
            }
            UserAction::Cancel => {
                self.deferred_answer = None;
                self.cancel();
            }
            UserAction::AddImage(bytes) => self.add_image(bytes, true),
            UserAction::ReAddImage(bytes) => self.add_image(bytes, false),
            UserAction::RemoveImage { id } => {
                self.images.retain(|(_, a, _)| a.id != id);
                self.emit_images();
            }
            UserAction::ClearImages => {
                self.image_epoch += 1;
                self.pending_images = 0;
                self.new_image = false;
                self.deferred_answer = None;
                self.images.clear();
                self.emit_images();
            }
            // The UI clears its caption rail locally on this action (no engine event is
            // needed); the engine forgets the captions so they are not sent as context either.
            UserAction::ClearTranscript => {
                self.buffer.clear();
                self.assembler.clear();
                self.last_question = None;
                self.spoken_since_answer = false;
            }
            UserAction::FollowUp { text } => {
                let text = text.trim().to_string();
                if text.is_empty() {
                    return self.emit_error(ProctalError::NothingToAnswer);
                }
                // In practice only the feedback screen has an answer to follow up on.
                if self
                    .practice
                    .as_ref()
                    .is_some_and(|p| p.step != PracticeStep::Feedback)
                {
                    return;
                }
                self.start_answer(text, false, true);
            }
            UserAction::StartPractice { count, mix } => self.start_practice(count, mix),
            UserAction::SubmitPracticeAnswer => self.submit_practice_answer(),
            UserAction::NextQuestion => self.next_question(),
            UserAction::EndPractice => {
                if self.practice.is_some() {
                    self.end_practice();
                }
            }
            UserAction::CopyAnswer => {
                let text = match &self.practice {
                    Some(p) if p.step == PracticeStep::Feedback => self.last_answer.clone(),
                    Some(_) => None,
                    None => self.last_answer.clone(),
                };
                if let Some(t) = text.filter(|t| !t.is_empty()) {
                    self.emit(EngineEvent::Clipboard(t));
                }
            }
        }
    }

    /// Queues an image for decoding. `fresh` = a new screenshot or paste (it steers what the
    /// answer shortcut answers); `false` for a reorder re-adding an image already attached.
    fn add_image(&mut self, bytes: bytes::Bytes, fresh: bool) {
        if self.images.len() + self.pending_images >= images::MAX_IMAGES {
            return self.emit_error(ProctalError::Unsupported(format!(
                "You can attach up to {} images",
                images::MAX_IMAGES
            )));
        }
        self.pending_images += 1;
        if fresh {
            self.new_image = true;
        }
        let seq = self.next_image_seq;
        self.next_image_seq += 1;
        let (tx, epoch) = (self.tx.clone(), self.image_epoch);
        tokio::task::spawn_blocking(move || {
            let _ = tx.send(Msg::ImageReady {
                epoch,
                seq,
                result: images::process_image(&bytes),
            });
        });
    }

    fn emit_images(&self) {
        self.emit(EngineEvent::Images(
            self.images.iter().map(|(_, _, t)| t.clone()).collect(),
        ));
    }

    fn cancel_suggestions(&mut self) {
        if let Some(c) = self.suggest_cancel.take() {
            c.cancel();
        }
    }

    /// Stops the in-flight live answer, if any, without a failure banner.
    fn cancel_answer(&mut self) {
        if let Some(a) = self.answer.take() {
            a.cancel.cancel();
        }
    }

    fn cancel(&mut self) {
        self.cancel_suggestions();
        if let Some(a) = self.answer.take() {
            a.cancel.cancel();
            self.refresh_phase();
            return;
        }
        match self.practice.as_ref().map(|p| p.step) {
            Some(PracticeStep::Asking) => self.end_practice(),
            Some(PracticeStep::Scoring) => {
                let gen = self.new_gen();
                if let Some(p) = self.practice.as_mut() {
                    p.cancel.cancel();
                    p.gen = gen;
                    p.cancel = self.root.child_token();
                }
                self.enter_answering(true);
            }
            Some(_) => {}
            None => {
                if self.listen.as_ref().is_some_and(|s| !s.ready) {
                    self.stop_listening();
                }
            }
        }
    }
}

/// Runs a structured (non-streamed to the UI) request and returns the whole text.
async fn collect(
    provider: Arc<dyn AnswerProvider>,
    req: AnswerRequest,
    cancel: CancellationToken,
) -> Result<String> {
    let mut stream = provider.stream(req, cancel.clone());
    let mut out = String::new();
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return Err(ProctalError::Cancelled),
            ev = stream.next() => match ev {
                Some(Ok(AnswerEvent::Delta(t))) => out.push_str(&t),
                Some(Ok(AnswerEvent::Done { .. })) | None => return Ok(out),
                Some(Err(e)) => return Err(e),
            }
        }
    }
}

/// Events that may be dropped when the UI channel is full: they are superseded by the next one.
fn is_droppable(ev: &EngineEvent) -> bool {
    match ev {
        EngineEvent::Caption(t) => !t.is_final,
        EngineEvent::Practice(PracticeEvent::Timer { .. }) | EngineEvent::Reconnecting { .. } => {
            true
        }
        _ => false,
    }
}
