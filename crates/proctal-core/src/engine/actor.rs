//! The engine actor: all session state lives here, on one task.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::prompt::practice::{self, ANSWER_SECONDS};
use crate::prompt::{build_instructions, build_user_message, keyword_hints, route, ContextRetriever, PromptMode};
use crate::transcript::{Conversation, QuestionAssembler, TranscriptBuffer};
use crate::{
    AnswerChunk, AnswerEvent, AnswerProvider, AnswerRequest, AppPreferences, Attachment, AttachmentThumb,
    AudioFrame, AudioSourceFactory, CaptionTurn, ChatMessage, ContextDocument, EngineDeps, EngineEvent,
    HistoryEntry, HistoryKind, HistorySink, Levels, PracticeEvent, PracticeFeedback, PracticeQuestion,
    PracticeStep, ProctalError, ProviderFactory, Result, Role, SessionPhase, Speaker, TranscriptionEvent,
    UserAction,
};

use super::images;

/// Answer deltas are coalesced into one chunk per this many milliseconds.
pub const STREAM_COALESCE_MS: u64 = 30;
/// Level updates are published at most this often (20 Hz).
pub const LEVEL_INTERVAL_MS: u64 = 50;
/// Interviewer frames (100 ms each) of pure silence before warning about system audio.
const SILENT_FRAMES: u32 = 50;
/// How long to wait for the transcriber's final flush after the candidate submits.
const FLUSH_GRACE_MS: u64 = 1500;
const RECENT_CAPTION_TURNS: usize = 30;

pub(crate) enum Msg {
    Action(UserAction),
    Level { gen: u64, speaker: Speaker, rms: f32 },
    Transcript { speaker: Speaker, event: TranscriptionEvent },
    SpeakerReady { gen: u64 },
    SpeakerEnded { gen: u64, speaker: Speaker, error: Option<ProctalError> },
    SilentSystem { gen: u64 },
    AnswerFinished { id: u64, result: Result<String> },
    ImageReady(Result<(Attachment, AttachmentThumb)>),
    QuestionsReady { gen: u64, result: Result<Vec<PracticeQuestion>> },
    Scored { gen: u64, result: Result<PracticeFeedback> },
    Tick { gen: u64, remaining: u16 },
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
}

impl Practice {
    fn answer_text(&self) -> String {
        self.turns.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(" ").trim().to_string()
    }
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
    next_gen: u64,
    answer: Option<InFlight>,
    next_answer_id: u64,
    buffer: TranscriptBuffer,
    assembler: QuestionAssembler,
    last_question: Option<String>,
    conversation: Conversation,
    last_answer: Option<String>,
    images: Vec<(Attachment, AttachmentThumb)>,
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
            next_gen: 0,
            answer: None,
            next_answer_id: 1,
            buffer: TranscriptBuffer::new(),
            assembler: QuestionAssembler::new(),
            last_question: None,
            conversation: Conversation::new(),
            last_answer: None,
            images: Vec::new(),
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

    fn emit(&self, ev: EngineEvent) {
        if self.events.try_send(ev).is_err() {
            tracing::warn!("event channel full or closed; dropped an event");
        }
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
        if self.practice.is_none() && self.listen.as_ref().is_some_and(|s| s.purpose == Purpose::Live) {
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
            Msg::Transcript { speaker, event } => self.on_transcript(speaker, event),
            Msg::SpeakerReady { gen } => {
                if let Some(s) = self.listen.as_mut().filter(|s| s.gen == gen) {
                    s.ready = true;
                    self.refresh_phase();
                }
            }
            Msg::SpeakerEnded { gen, speaker, error } => self.on_speaker_ended(gen, speaker, error),
            Msg::SilentSystem { gen } => {
                if self.listen.as_ref().is_some_and(|s| s.gen == gen) {
                    self.emit_error(ProctalError::SilentSystemAudio);
                }
            }
            Msg::AnswerFinished { id, result } => self.on_answer_finished(id, result),
            Msg::ImageReady(r) => match r {
                Ok(pair) => {
                    if self.images.len() >= images::MAX_IMAGES {
                        self.emit_error(ProctalError::Unsupported(format!(
                            "You can attach up to {} images",
                            images::MAX_IMAGES
                        )));
                    } else {
                        self.images.push(pair);
                        self.emit_images();
                    }
                }
                Err(e) => self.emit_error(e),
            },
            Msg::QuestionsReady { gen, result } => self.on_questions(gen, result),
            Msg::Scored { gen, result } => self.on_scored(gen, result),
            Msg::Tick { gen, remaining } => {
                if self.practice.as_ref().is_some_and(|p| p.gen == gen && p.step == PracticeStep::Answering) {
                    self.emit(EngineEvent::Practice(PracticeEvent::Timer { remaining_s: remaining }));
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
                let typed = typed.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
                let question = typed
                    .or_else(|| self.assembler.take())
                    .or_else(|| self.last_question.clone());
                match question {
                    Some(q) => {
                        self.last_question = Some(q.clone());
                        self.start_answer(q, false);
                    }
                    None => self.emit_error(ProctalError::Unsupported(
                        "Nothing to answer yet. Wait for a question or type one".into(),
                    )),
                }
            }
            UserAction::AnswerImages => {
                if self.practice.is_some() {
                    return;
                }
                if self.images.is_empty() {
                    self.emit_error(ProctalError::Unsupported("Add an image first".into()));
                    return;
                }
                let q = self
                    .assembler
                    .take()
                    .or_else(|| self.last_question.clone())
                    .unwrap_or_else(|| "Answer the question shown in the attached image(s).".into());
                self.start_answer(q, true);
            }
            UserAction::Cancel => self.cancel(),
            UserAction::AddImage(bytes) => {
                let tx = self.tx.clone();
                tokio::task::spawn_blocking(move || {
                    let _ = tx.send(Msg::ImageReady(images::process_image(&bytes)));
                });
            }
            UserAction::RemoveImage { id } => {
                self.images.retain(|(a, _)| a.id != id);
                self.emit_images();
            }
            UserAction::ClearImages => {
                self.images.clear();
                self.emit_images();
            }
            UserAction::ClearTranscript => {
                self.buffer.clear();
                self.assembler.clear();
                self.last_question = None;
            }
            UserAction::StartPractice { count, .. } => self.start_practice(count), // TODO(M2): honour `mix`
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

    fn emit_images(&self) {
        self.emit(EngineEvent::Images(self.images.iter().map(|(_, t)| t.clone()).collect()));
    }

    fn cancel(&mut self) {
        if let Some(a) = self.answer.take() {
            a.cancel.cancel();
            self.refresh_phase();
            return;
        }
        match self.practice.as_ref().map(|p| p.step) {
            Some(PracticeStep::Asking) => self.end_practice(),
            Some(PracticeStep::Scoring) => {
                if let Some(p) = self.practice.as_mut() {
                    p.cancel.cancel();
                    p.gen += 1;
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

    // ------------------------------------------------------------------ listening

    fn start_listening(&mut self) {
        let prefs = self.prefs();
        let mut speakers = vec![Speaker::Interviewer];
        if prefs.mic_enabled {
            speakers.push(Speaker::Candidate);
        }
        if self.start_session(Purpose::Live, &speakers) {
            self.refresh_phase();
        }
    }

    fn stop_listening(&mut self) {
        if let Some(s) = self.listen.take() {
            s.cancel.cancel();
        }
        self.levels = Levels::default();
        self.levels_tx.send_replace(self.levels);
        self.refresh_phase();
    }

    /// Opens audio and runs transcription for `speakers`. False if it couldn't start.
    fn start_session(&mut self, purpose: Purpose, speakers: &[Speaker]) -> bool {
        let prefs = self.prefs();
        let provider = match self.providers.transcription(&prefs) {
            Ok(p) => p,
            Err(e) => {
                self.emit_error(e);
                return false;
            }
        };
        if let Some(old) = self.listen.take() {
            old.cancel.cancel();
        }
        self.next_gen += 1;
        let gen = self.next_gen;
        let cancel = self.root.child_token();
        let hints = keyword_hints(&self.docs(), 20);
        for &speaker in speakers {
            let device = match speaker {
                Speaker::Interviewer => prefs.output_device.clone(),
                Speaker::Candidate => prefs.input_device.clone(),
            };
            tokio::spawn(run_speaker(
                self.audio.clone(),
                provider.clone(),
                speaker,
                device,
                hints.clone(),
                cancel.clone(),
                self.tx.clone(),
                gen,
            ));
        }
        self.listen = Some(Session {
            gen,
            cancel,
            live: speakers.iter().copied().collect(),
            ready: false,
            purpose,
        });
        true
    }

    fn on_speaker_ended(&mut self, gen: u64, speaker: Speaker, error: Option<ProctalError>) {
        let Some(s) = self.listen.as_mut().filter(|s| s.gen == gen) else { return };
        s.live.remove(&speaker);
        let cancelled = s.cancel.is_cancelled();
        let purpose = s.purpose;
        let none_left = s.live.is_empty();
        if cancelled {
            if none_left && purpose == Purpose::Practice {
                let flushing = self.practice.as_ref().is_some_and(|p| p.flush_deadline.is_some());
                if flushing {
                    self.begin_scoring();
                }
            }
            return;
        }
        let err = error.unwrap_or_else(|| ProctalError::Device("the audio stream ended".into()));
        self.emit_error(err);
        match purpose {
            Purpose::Practice => self.end_practice(),
            Purpose::Live => {
                if speaker == Speaker::Interviewer || none_left {
                    self.stop_listening();
                }
            }
        }
    }

    fn on_level(&mut self, gen: u64, speaker: Speaker, rms: f32) {
        if !self.listen.as_ref().is_some_and(|s| s.gen == gen) {
            return;
        }
        let rms = rms.clamp(0.0, 1.0);
        match speaker {
            Speaker::Interviewer => self.levels.interviewer = rms,
            Speaker::Candidate => self.levels.candidate = rms,
        }
        let now = Instant::now();
        let due = self
            .last_level_emit
            .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(LEVEL_INTERVAL_MS));
        if due {
            self.last_level_emit = Some(now);
            self.levels_tx.send_replace(self.levels);
        }
    }

    fn on_transcript(&mut self, speaker: Speaker, event: TranscriptionEvent) {
        match &event {
            TranscriptionEvent::Reconnecting { attempt } => {
                tracing::info!(attempt, ?speaker, "transcription reconnecting");
                return;
            }
            TranscriptionEvent::Error(e) => {
                self.emit_error(e.clone());
                if !matches!(e, ProctalError::SilentSystemAudio) {
                    if self.practice.is_some() {
                        self.end_practice();
                    } else {
                        self.stop_listening();
                    }
                }
                return;
            }
            _ => {}
        }
        let Some(turn) = self.buffer.accept(speaker, &event, wall_ms()) else { return };
        let in_practice = self.practice.is_some();
        if in_practice || self.prefs().show_captions {
            self.emit(EngineEvent::Caption(turn.clone()));
        }
        match (&mut self.practice, speaker) {
            (Some(p), Speaker::Candidate) => upsert_turn(&mut p.turns, &turn),
            (None, Speaker::Interviewer) => self.assembler.accept(&turn, self.mono_ms()),
            _ => {}
        }
    }

    fn on_timer(&mut self) {
        let now = self.mono_ms();
        if self.practice.is_some() {
            let due = self
                .practice
                .as_ref()
                .and_then(|p| p.flush_deadline)
                .is_some_and(|d| Instant::now() >= d);
            if due {
                self.begin_scoring();
            }
            return;
        }
        if let Some(q) = self.assembler.flush(now) {
            self.last_question = Some(q.clone());
            let auto = self.prefs().auto_answer;
            if auto
                && self.answer.is_none()
                && self.listen.as_ref().is_some_and(|s| s.purpose == Purpose::Live && s.ready)
                && QuestionAssembler::looks_like_question(&q)
            {
                self.start_answer(q, false);
            }
        }
    }

    // ------------------------------------------------------------------ answers

    fn start_answer(&mut self, question: String, use_images: bool) {
        let prefs = self.prefs();
        let provider = match self.providers.answer(&prefs) {
            Ok(p) => p,
            Err(e) => return self.emit_error(e),
        };
        let images: Vec<Attachment> = if use_images {
            self.images.iter().map(|(a, _)| a.clone()).collect()
        } else {
            Vec::new()
        };
        let route = match route(&prefs, &question, !images.is_empty()) {
            Ok(r) => r,
            Err(e) => return self.emit_error(e),
        };
        let docs = self.docs();
        let budget = match route.kind {
            crate::prompt::RouteKind::Fast => 3_000,
            crate::prompt::RouteKind::Deep => 6_000,
        };
        let passages = ContextRetriever::new(&docs).retrieve(&question, budget);
        let captions = self.buffer.recent_text(RECENT_CAPTION_TURNS);
        let mut messages = self.conversation.messages();
        messages.push(ChatMessage {
            role: Role::User,
            text: build_user_message(&question, &passages, &captions, images.len()),
        });
        let req = AnswerRequest {
            model: route.model,
            reasoning: route.reasoning,
            instructions: build_instructions(&prefs, PromptMode::Answer),
            messages,
            images,
            json_schema: None,
        };
        if let Some(old) = self.answer.take() {
            old.cancel.cancel();
        }
        let id = self.next_answer_id;
        self.next_answer_id += 1;
        let cancel = self.root.child_token();
        self.answer = Some(InFlight { id, cancel: cancel.clone(), question: question.clone() });
        self.emit(EngineEvent::Answer(AnswerChunk::Start { answer_id: id, question }));
        self.refresh_phase();
        tokio::spawn(run_answer(provider, req, cancel, self.events.clone(), self.tx.clone(), id));
    }

    fn on_answer_finished(&mut self, id: u64, result: Result<String>) {
        if !self.answer.as_ref().is_some_and(|a| a.id == id) {
            return;
        }
        let Some(done) = self.answer.take() else { return };
        if let Ok(text) = result {
            self.conversation.push(done.question.clone(), text.clone());
            self.last_answer = Some(text.clone());
            if self.prefs().save_history {
                self.append_history(HistoryEntry {
                    id: Uuid::new_v4(),
                    at_ms: wall_ms(),
                    kind: HistoryKind::Answer,
                    question: done.question,
                    answer: text,
                    feedback: None,
                });
            }
        }
        self.refresh_phase();
    }

    fn append_history(&self, entry: HistoryEntry) {
        // A single small append; done inline so ordering with events stays simple.
        if let Err(e) = self.history.append(&entry) {
            self.emit_error(e);
        }
    }

    // ------------------------------------------------------------------ practice

    fn start_practice(&mut self, count: Option<u8>) {
        if self.practice.is_some() {
            return;
        }
        let prefs = self.prefs();
        let count = practice::clamp_count(count);
        let req = match practice::questions_request(&prefs, &self.docs(), count) {
            Ok(r) => r,
            Err(e) => return self.emit_error(e),
        };
        let provider = match self.providers.answer(&prefs) {
            Ok(p) => p,
            Err(e) => return self.emit_error(e),
        };
        if let Some(a) = self.answer.take() {
            a.cancel.cancel();
        }
        if self.listen.is_some() {
            self.stop_listening();
        }
        let cancel = self.root.child_token();
        self.practice = Some(Practice {
            questions: Vec::new(),
            current: 0,
            step: PracticeStep::Asking,
            gen: 1,
            cancel: cancel.clone(),
            turns: Vec::new(),
            flush_deadline: None,
        });
        self.refresh_phase();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = match collect(provider, req, cancel).await {
                Ok(text) => practice::parse_questions(&text, count),
                Err(e) => Err(e),
            };
            let _ = tx.send(Msg::QuestionsReady { gen: 1, result });
        });
    }

    fn on_questions(&mut self, gen: u64, result: Result<Vec<PracticeQuestion>>) {
        if !self.practice.as_ref().is_some_and(|p| p.gen == gen && p.step == PracticeStep::Asking) {
            return;
        }
        match result {
            Ok(qs) => {
                if let Some(p) = self.practice.as_mut() {
                    p.questions = qs;
                    p.current = 0;
                }
                self.show_question();
            }
            Err(e) => {
                if e != ProctalError::Cancelled {
                    self.emit_error(e);
                }
                self.end_practice();
            }
        }
    }

    /// Emits the current question and starts the answer phase.
    fn show_question(&mut self) {
        let Some(q) = self.practice.as_ref().and_then(|p| p.questions.get(p.current).cloned()) else {
            return self.end_practice();
        };
        self.emit(EngineEvent::Practice(PracticeEvent::Question(q)));
        self.enter_answering(false);
    }

    /// Opens the mic and starts the countdown. `keep_turns` keeps what was already said.
    fn enter_answering(&mut self, keep_turns: bool) {
        let gen = {
            let Some(p) = self.practice.as_mut() else { return };
            p.cancel.cancel();
            p.cancel = self.root.child_token();
            p.gen += 1;
            p.step = PracticeStep::Answering;
            p.flush_deadline = None;
            if !keep_turns {
                p.turns.clear();
            }
            p.gen
        };
        self.refresh_phase();
        if !self.start_session(Purpose::Practice, &[Speaker::Candidate]) {
            return self.end_practice();
        }
        self.emit(EngineEvent::Practice(PracticeEvent::Timer { remaining_s: ANSWER_SECONDS }));
        let (tx, cancel) = (self.tx.clone(), self.practice.as_ref().map(|p| p.cancel.clone()).unwrap_or_default());
        tokio::spawn(async move {
            let mut remaining = ANSWER_SECONDS;
            let mut iv = tokio::time::interval_at(Instant::now() + Duration::from_secs(1), Duration::from_secs(1));
            while remaining > 0 {
                tokio::select! {
                    _ = cancel.cancelled() => return,
                    _ = iv.tick() => {
                        remaining -= 1;
                        if tx.send(Msg::Tick { gen, remaining }).is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }

    fn submit_practice_answer(&mut self) {
        if !self.practice.as_ref().is_some_and(|p| p.step == PracticeStep::Answering) {
            return;
        }
        let mic_live = self.listen.as_ref().is_some_and(|s| !s.live.is_empty());
        if let Some(p) = self.practice.as_mut() {
            p.cancel.cancel(); // stops the countdown
            p.cancel = self.root.child_token();
            p.gen += 1;
            p.step = PracticeStep::Scoring;
            p.flush_deadline = Some(Instant::now() + Duration::from_millis(FLUSH_GRACE_MS));
        }
        if let Some(s) = &self.listen {
            s.cancel.cancel(); // the transcriber flushes its final text, then the stream ends
        }
        self.levels = Levels::default();
        self.levels_tx.send_replace(self.levels);
        self.refresh_phase();
        if !mic_live {
            self.begin_scoring();
        }
    }

    fn begin_scoring(&mut self) {
        let prefs = self.prefs();
        let (question, answer, gen, cancel) = {
            let Some(p) = self.practice.as_mut() else { return };
            p.flush_deadline = None;
            let Some(q) = p.questions.get(p.current).cloned() else { return };
            (q, p.answer_text(), p.gen, p.cancel.clone())
        };
        self.listen = None;
        if answer.is_empty() {
            self.emit_error(ProctalError::Unsupported(
                "No answer was captured. Check your microphone and try again".into(),
            ));
            return self.enter_answering(true);
        }
        let setup = practice::scoring_request(&prefs, &self.docs(), &question, &answer)
            .and_then(|req| self.providers.answer(&prefs).map(|p| (req, p)));
        let (req, provider) = match setup {
            Ok(x) => x,
            Err(e) => {
                self.emit_error(e);
                return self.enter_answering(true);
            }
        };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = match collect(provider, req, cancel).await {
                Ok(text) => practice::parse_feedback(&text, question.index),
                Err(e) => Err(e),
            };
            let _ = tx.send(Msg::Scored { gen, result });
        });
    }

    fn on_scored(&mut self, gen: u64, result: Result<PracticeFeedback>) {
        if !self.practice.as_ref().is_some_and(|p| p.gen == gen && p.step == PracticeStep::Scoring) {
            return;
        }
        match result {
            Ok(fb) => {
                let (question, answer) = {
                    let p = self.practice.as_mut().expect("checked above");
                    p.step = PracticeStep::Feedback;
                    (
                        p.questions.get(p.current).map(|q| q.text.clone()).unwrap_or_default(),
                        p.answer_text(),
                    )
                };
                self.last_answer = Some(fb.model_answer.clone());
                self.emit(EngineEvent::Practice(PracticeEvent::Feedback(fb.clone())));
                if self.prefs().save_history {
                    self.append_history(HistoryEntry {
                        id: Uuid::new_v4(),
                        at_ms: wall_ms(),
                        kind: HistoryKind::Practice,
                        question,
                        answer,
                        feedback: Some(fb),
                    });
                }
                self.refresh_phase();
            }
            Err(e) => {
                if e != ProctalError::Cancelled {
                    self.emit_error(e);
                }
                self.enter_answering(true);
            }
        }
    }

    fn next_question(&mut self) {
        let Some(p) = self.practice.as_mut().filter(|p| p.step == PracticeStep::Feedback) else { return };
        if p.current + 1 < p.questions.len() {
            p.current += 1;
            self.show_question();
        } else {
            self.end_practice();
        }
    }

    fn end_practice(&mut self) {
        if let Some(p) = self.practice.take() {
            p.cancel.cancel();
        }
        if let Some(s) = self.listen.take() {
            s.cancel.cancel();
        }
        self.levels = Levels::default();
        self.levels_tx.send_replace(self.levels);
        self.emit(EngineEvent::Practice(PracticeEvent::Finished));
        self.refresh_phase();
    }
}

fn upsert_turn(turns: &mut Vec<(u64, String)>, turn: &CaptionTurn) {
    match turns.iter_mut().find(|(id, _)| *id == turn.id) {
        Some(slot) => slot.1 = turn.text.clone(),
        None => turns.push((turn.id, turn.text.clone())),
    }
}

// ---------------------------------------------------------------------- tasks

#[allow(clippy::too_many_arguments)]
async fn run_speaker(
    audio: Arc<dyn AudioSourceFactory>,
    provider: Arc<dyn crate::TranscriptionProvider>,
    speaker: Speaker,
    device: Option<String>,
    hints: Vec<String>,
    cancel: CancellationToken,
    tx: mpsc::UnboundedSender<Msg>,
    gen: u64,
) {
    let opened = tokio::select! {
        _ = cancel.cancelled() => {
            let _ = tx.send(Msg::SpeakerEnded { gen, speaker, error: None });
            return;
        }
        r = audio.open(speaker, device) => r,
    };
    let stream = match opened {
        Ok(s) => s,
        Err(e) => {
            let _ = tx.send(Msg::SpeakerEnded { gen, speaker, error: Some(e) });
            return;
        }
    };
    let _ = tx.send(Msg::SpeakerReady { gen });
    let tap_tx = tx.clone();
    let mut silent = 0u32;
    let tapped = stream
        .map(move |f: AudioFrame| {
            let _ = tap_tx.send(Msg::Level { gen, speaker, rms: f.rms });
            if speaker == Speaker::Interviewer {
                if f.rms < 1e-4 {
                    silent += 1;
                    if silent == SILENT_FRAMES {
                        let _ = tap_tx.send(Msg::SilentSystem { gen });
                    }
                } else {
                    silent = 0;
                }
            }
            f
        })
        .boxed();
    let mut events = provider.run(speaker, hints, tapped, cancel.clone());
    while let Some(event) = events.next().await {
        if tx.send(Msg::Transcript { speaker, event }).is_err() {
            return;
        }
    }
    let _ = tx.send(Msg::SpeakerEnded { gen, speaker, error: None });
}

async fn run_answer(
    provider: Arc<dyn AnswerProvider>,
    req: AnswerRequest,
    cancel: CancellationToken,
    events: mpsc::Sender<EngineEvent>,
    tx: mpsc::UnboundedSender<Msg>,
    id: u64,
) {
    let send = |c: AnswerChunk| {
        let events = events.clone();
        async move {
            let _ = events.send(EngineEvent::Answer(c)).await;
        }
    };
    let mut stream = provider.stream(req, cancel.clone());
    let mut pending = String::new();
    let mut full = String::new();
    let mut tick = tokio::time::interval_at(
        Instant::now() + Duration::from_millis(STREAM_COALESCE_MS),
        Duration::from_millis(STREAM_COALESCE_MS),
    );
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut usage = None;
    let mut tier = None;
    let outcome: Result<()> = loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break Err(ProctalError::Cancelled),
            _ = tick.tick() => {
                if !pending.is_empty() {
                    send(AnswerChunk::Delta { answer_id: id, text: std::mem::take(&mut pending) }).await;
                }
            }
            ev = stream.next() => match ev {
                Some(Ok(AnswerEvent::Delta(t))) => {
                    full.push_str(&t);
                    pending.push_str(&t);
                }
                Some(Ok(AnswerEvent::Done { usage: u, tier: t })) => {
                    usage = u;
                    tier = t;
                    break Ok(());
                }
                Some(Err(e)) => break Err(e),
                None => break Ok(()),
            }
        }
    };
    match outcome {
        Ok(()) => {
            if !pending.is_empty() {
                send(AnswerChunk::Delta { answer_id: id, text: pending }).await;
            }
            send(AnswerChunk::Done { answer_id: id, usage, tier }).await;
            let _ = tx.send(Msg::AnswerFinished { id, result: Ok(full) });
        }
        Err(e) => {
            if e == ProctalError::Cancelled {
                send(AnswerChunk::Failed { answer_id: id, message: e.to_string() }).await;
            } else {
                if !pending.is_empty() {
                    send(AnswerChunk::Delta { answer_id: id, text: pending }).await;
                }
                send(AnswerChunk::Failed { answer_id: id, message: e.to_string() }).await;
                let _ = events.send(EngineEvent::Error(e.clone())).await;
            }
            let _ = tx.send(Msg::AnswerFinished { id, result: Err(e) });
        }
    }
}

/// Runs a structured (non-streamed to the UI) request and returns the whole text.
async fn collect(provider: Arc<dyn AnswerProvider>, req: AnswerRequest, cancel: CancellationToken) -> Result<String> {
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
