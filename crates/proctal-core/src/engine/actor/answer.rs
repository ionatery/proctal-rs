//! Live answers: routing, streaming to the UI, history.

use super::*;

impl Actor {
    /// The Answer action. Question precedence: typed, a new spoken question, the default image
    /// prompt when an image arrived since the last answer, the previous question, then the
    /// default image prompt when images are attached. Attached images always ride along.
    pub(super) fn answer_now(&mut self, typed: Option<String>) {
        let has_images = !self.images.is_empty();
        let fresh_image = self.new_image && has_images && !self.spoken_since_answer;
        let real = match typed {
            Some(t) => Some(t),
            None => self.assembler.take(),
        };
        let question = match real {
            Some(q) => {
                self.last_question = Some(q.clone());
                q
            }
            None if fresh_image => images::DEFAULT_IMAGE_PROMPT.into(),
            None => match self.last_question.clone() {
                Some(q) => q,
                None if has_images => images::DEFAULT_IMAGE_PROMPT.into(),
                None if self.system_audio_silent() => {
                    return self.emit_error(ProctalError::SilentSystemAudio);
                }
                None => return self.emit_error(ProctalError::NothingToAnswer),
            },
        };
        self.start_answer(question, has_images, true);
    }

    /// "Answer from images": the attached screenshots and nothing else. A pending spoken
    /// question stays for the next Answer, and the recent captions are not sent as context.
    pub(super) fn answer_images_only(&mut self) {
        if self.images.is_empty() {
            return self.emit_error(ProctalError::Unsupported("Add an image first".into()));
        }
        self.start_answer(images::DEFAULT_IMAGE_PROMPT.into(), true, false);
    }

    pub(super) fn start_answer(&mut self, question: String, use_images: bool, with_captions: bool) {
        let prefs = self.prefs();
        let provider = match self.providers.answer(&prefs) {
            Ok(p) => p,
            Err(e) => return self.emit_error(e),
        };
        let images: Vec<Attachment> = if use_images {
            self.images.iter().map(|(_, a, _)| a.clone()).collect()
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
        let captions = if with_captions {
            self.buffer.recent_text(RECENT_CAPTION_TURNS)
        } else {
            String::new()
        };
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
        self.cancel_answer();
        self.cancel_suggestions();
        let id = self.next_answer_id;
        self.next_answer_id += 1;
        let cancel = self.root.child_token();
        self.spoken_since_answer = false;
        if use_images {
            self.new_image = false;
        }
        self.answer = Some(InFlight {
            id,
            cancel: cancel.clone(),
            question: question.clone(),
        });
        self.emit(EngineEvent::Answer(AnswerChunk::Start {
            answer_id: id,
            question,
        }));
        self.refresh_phase();
        tokio::spawn(run_answer(
            provider,
            req,
            cancel,
            self.events.clone(),
            self.tx.clone(),
            id,
        ));
    }

    pub(super) fn on_answer_finished(&mut self, id: u64, result: Result<String>) {
        if !self.answer.as_ref().is_some_and(|a| a.id == id) {
            return;
        }
        let Some(done) = self.answer.take() else {
            return;
        };
        if let Ok(text) = result {
            self.conversation.push(done.question.clone(), text.clone());
            self.last_answer = Some(text.clone());
            self.spawn_suggestions(done.id, &done.question, &text);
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

    /// After `Done`, asks the fast model for likely interviewer follow-ups. Runs detached and
    /// cancellable; any failure is logged and otherwise silent, and it never delays `Done`.
    fn spawn_suggestions(&mut self, answer_id: u64, question: &str, answer: &str) {
        let prefs = self.prefs();
        if !prefs.suggest_follow_ups || answer.trim().is_empty() {
            return;
        }
        let Ok(provider) = self.providers.answer(&prefs) else {
            return;
        };
        let Ok(req) = suggestions::request(&prefs, &self.docs(), question, answer) else {
            return;
        };
        let cancel = self.root.child_token();
        self.suggest_cancel = Some(cancel.clone());
        let events = self.events.clone();
        tokio::spawn(async move {
            let items = match collect(provider, req, cancel.clone()).await {
                Ok(text) => suggestions::parse(&text),
                Err(e) => {
                    tracing::debug!("follow-up suggestions skipped: {e}");
                    return;
                }
            };
            if items.is_empty() {
                return;
            }
            tokio::select! {
                _ = cancel.cancelled() => {}
                _ = events.send(EngineEvent::Suggestions { answer_id, items }) => {}
            }
        });
    }

    pub(super) fn append_history(&self, entry: HistoryEntry) {
        // A single small append; done inline so ordering with events stays simple.
        if let Err(e) = self.history.append(&entry) {
            self.emit_error(e);
        }
    }
}

/// How long a terminal chunk may wait for room in a stalled UI channel.
const FINAL_SEND_TIMEOUT: Duration = Duration::from_secs(2);

async fn run_answer(
    provider: Arc<dyn AnswerProvider>,
    req: AnswerRequest,
    cancel: CancellationToken,
    events: mpsc::Sender<EngineEvent>,
    tx: mpsc::UnboundedSender<Msg>,
    id: u64,
) {
    // Mid-stream deltas give way to cancel; the closing events still get a bounded wait.
    let send_live = |c: AnswerChunk| {
        let (events, cancel) = (events.clone(), cancel.clone());
        async move {
            tokio::select! {
                _ = cancel.cancelled() => {}
                _ = events.send(EngineEvent::Answer(c)) => {}
            }
        }
    };
    let send_final = |ev: EngineEvent| {
        let events = events.clone();
        async move {
            let _ = tokio::time::timeout(FINAL_SEND_TIMEOUT, events.send(ev)).await;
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
                    send_live(AnswerChunk::Delta { answer_id: id, text: std::mem::take(&mut pending) }).await;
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
    let chunk = |c: AnswerChunk| EngineEvent::Answer(c);
    match outcome {
        Ok(()) => {
            if !pending.is_empty() {
                send_final(chunk(AnswerChunk::Delta {
                    answer_id: id,
                    text: pending,
                }))
                .await;
            }
            send_final(chunk(AnswerChunk::Done {
                answer_id: id,
                usage,
                tier,
            }))
            .await;
            let _ = tx.send(Msg::AnswerFinished {
                id,
                result: Ok(full),
            });
        }
        Err(e) => {
            if e == ProctalError::Cancelled {
                // The user pressed Stop: close the answer quietly (no failure banner).
                send_final(chunk(AnswerChunk::Done {
                    answer_id: id,
                    usage: None,
                    tier: None,
                }))
                .await;
            } else {
                if !pending.is_empty() {
                    send_final(chunk(AnswerChunk::Delta {
                        answer_id: id,
                        text: pending,
                    }))
                    .await;
                }
                send_final(chunk(AnswerChunk::Failed {
                    answer_id: id,
                    message: e.to_string(),
                }))
                .await;
                send_final(EngineEvent::Error(e.clone())).await;
            }
            let _ = tx.send(Msg::AnswerFinished { id, result: Err(e) });
        }
    }
}
