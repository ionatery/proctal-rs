//! Mock-interview practice: question generation, the answer countdown, scoring.

use super::*;

impl Actor {
    pub(super) fn start_practice(&mut self, count: Option<u8>, mix: Option<BTreeMap<String, u8>>) {
        if self.practice.is_some() {
            return;
        }
        // A live answer waiting for a screenshot to decode must not fire inside practice.
        self.deferred_answer = None;
        let prefs = self.prefs();
        let count = practice::clamp_count(count);
        let req = match practice::questions_request(&prefs, &self.docs(), count, mix.as_ref()) {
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
        self.cancel_suggestions();
        let cancel = self.root.child_token();
        let gen = self.new_gen();
        self.practice = Some(Practice {
            questions: Vec::new(),
            current: 0,
            step: PracticeStep::Asking,
            gen,
            cancel: cancel.clone(),
            turns: Vec::new(),
            flush_deadline: None,
            follow_up: None,
        });
        self.refresh_phase();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = match collect(provider, req, cancel).await {
                Ok(text) => practice::parse_questions(&text, count),
                Err(e) => Err(e),
            };
            let _ = tx.send(Msg::QuestionsReady { gen, result });
        });
    }

    pub(super) fn on_questions(&mut self, gen: u64, result: Result<Vec<PracticeQuestion>>) {
        if !self
            .practice
            .as_ref()
            .is_some_and(|p| p.gen == gen && p.step == PracticeStep::Asking)
        {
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
    pub(super) fn show_question(&mut self) {
        let Some(q) = self
            .practice
            .as_ref()
            .and_then(|p| p.questions.get(p.current).cloned())
        else {
            return self.end_practice();
        };
        self.emit(EngineEvent::Practice(PracticeEvent::Question(q)));
        self.enter_answering(false);
    }

    /// Opens the mic and starts the countdown. `keep_turns` keeps what was already said.
    pub(super) fn enter_answering(&mut self, keep_turns: bool) {
        if self.practice.is_none() {
            return;
        }
        let gen = self.new_gen();
        let Some(p) = self.practice.as_mut() else {
            return;
        };
        p.cancel.cancel();
        p.cancel = self.root.child_token();
        p.gen = gen;
        p.step = PracticeStep::Answering;
        p.flush_deadline = None;
        if !keep_turns {
            p.turns.clear();
        }
        self.refresh_phase();
        if !self.start_session(Purpose::Practice, &[Speaker::Candidate]) {
            return self.end_practice();
        }
        self.emit(EngineEvent::Practice(PracticeEvent::Timer {
            remaining_s: ANSWER_SECONDS,
        }));
        let Some(cancel) = self.practice.as_ref().map(|p| p.cancel.clone()) else {
            return;
        };
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let mut remaining = ANSWER_SECONDS;
            let mut iv = tokio::time::interval_at(
                Instant::now() + Duration::from_secs(1),
                Duration::from_secs(1),
            );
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

    pub(super) fn submit_practice_answer(&mut self) {
        if !self
            .practice
            .as_ref()
            .is_some_and(|p| p.step == PracticeStep::Answering)
        {
            return;
        }
        let mic_live = self.listen.as_ref().is_some_and(|s| !s.live.is_empty());
        let gen = self.new_gen();
        if let Some(p) = self.practice.as_mut() {
            p.cancel.cancel(); // stops the countdown
            p.cancel = self.root.child_token();
            p.gen = gen;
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

    pub(super) fn begin_scoring(&mut self) {
        let prefs = self.prefs();
        let (question, answer, gen, cancel) = {
            let Some(p) = self.practice.as_mut() else {
                return;
            };
            p.flush_deadline = None;
            let Some(q) = p.questions.get(p.current).cloned() else {
                return;
            };
            (q, p.answer_text(), p.gen, p.cancel.clone())
        };
        self.listen = None;
        if answer.is_empty() {
            self.emit_error(ProctalError::NoAnswerCaptured);
            return self.enter_answering(true);
        }
        let setup = practice::scoring_request(
            &prefs,
            &self.docs(),
            &question,
            &answer,
            prefs.practice_follow_ups,
        )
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
                Ok(text) => practice::parse_feedback(&text, question.index)
                    .map(|fb| (fb, practice::parse_follow_up(&text))),
                Err(e) => Err(e),
            };
            let _ = tx.send(Msg::Scored { gen, result });
        });
    }

    pub(super) fn on_scored(
        &mut self,
        gen: u64,
        result: Result<(PracticeFeedback, Option<String>)>,
    ) {
        if !self
            .practice
            .as_ref()
            .is_some_and(|p| p.gen == gen && p.step == PracticeStep::Scoring)
        {
            return;
        }
        match result {
            Ok((fb, follow_up)) => {
                let (question, answer) = {
                    let p = self.practice.as_mut().expect("checked above");
                    p.step = PracticeStep::Feedback;
                    p.follow_up = follow_up;
                    (
                        p.questions
                            .get(p.current)
                            .map(|q| q.text.clone())
                            .unwrap_or_default(),
                        p.answer_text(),
                    )
                };
                // Seed the chat so a FollowUp on this feedback has the question, the answer and
                // the critique as context (this replaces any live-answer context).
                self.conversation = Conversation::new();
                self.conversation.push(
                    format!(
                        "Practice interview question: {question}\n\nMy spoken answer:\n{answer}"
                    ),
                    practice::feedback_digest(&fb),
                );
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

    pub(super) fn next_question(&mut self) {
        if !self
            .practice
            .as_ref()
            .is_some_and(|p| p.step == PracticeStep::Feedback)
        {
            return;
        }
        self.cancel_answer();
        let Some(p) = self.practice.as_mut() else {
            return;
        };
        if let Some(text) = p.follow_up.take() {
            // The follow-up shares its parent's number and does not count toward `total`.
            if let Some(parent) = p.questions.get(p.current).cloned() {
                let follow = PracticeQuestion {
                    index: parent.index,
                    total: parent.total,
                    text,
                    category: parent.category.clone(),
                    follow_up_of: Some(parent.index),
                };
                p.questions.insert(p.current + 1, follow);
            }
        }
        if p.current + 1 < p.questions.len() {
            p.current += 1;
            self.show_question();
        } else {
            self.end_practice();
        }
    }

    pub(super) fn end_practice(&mut self) {
        self.cancel_answer();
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

pub(super) fn upsert_turn(turns: &mut Vec<(u64, String)>, turn: &CaptionTurn) {
    match turns.iter_mut().find(|(id, _)| *id == turn.id) {
        Some(slot) => slot.1 = turn.text.clone(),
        None => turns.push((turn.id, turn.text.clone())),
    }
}
