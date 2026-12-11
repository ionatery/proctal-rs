//! Listening sessions: audio + transcription per speaker, levels, captions, the question timer.

use super::*;

impl Actor {
    pub(super) fn start_listening(&mut self) {
        let prefs = self.prefs();
        let mut speakers = vec![Speaker::Interviewer];
        if prefs.mic_enabled {
            speakers.push(Speaker::Candidate);
        }
        if self.start_session(Purpose::Live, &speakers) {
            self.refresh_phase();
        }
    }

    pub(super) fn stop_listening(&mut self) {
        self.retire_listen();
        self.levels = Levels::default();
        self.levels_tx.send_replace(self.levels);
        self.refresh_phase();
    }

    /// Cancels the live session. The transcription providers flush on cancel and emit the final
    /// texts of the last segments afterwards, so its generation stays accepted for transcript
    /// events (and only those).
    fn retire_listen(&mut self) {
        if let Some(s) = self.listen.take() {
            s.cancel.cancel();
            if s.purpose == Purpose::Live {
                self.retired.push(s.gen);
            }
        }
    }

    /// Opens audio and runs transcription for `speakers`. False if it couldn't start.
    pub(super) fn start_session(&mut self, purpose: Purpose, speakers: &[Speaker]) -> bool {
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
        // A new session supersedes whatever the stopped one still flushes.
        self.retired.clear();
        let gen = self.new_gen();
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
            silent: false,
            heard: false,
        });
        true
    }

    pub(super) fn on_speaker_ended(
        &mut self,
        gen: u64,
        speaker: Speaker,
        error: Option<ProctalError>,
    ) {
        let Some(s) = self.listen.as_mut().filter(|s| s.gen == gen) else {
            return;
        };
        s.live.remove(&speaker);
        let cancelled = s.cancel.is_cancelled();
        let purpose = s.purpose;
        let none_left = s.live.is_empty();
        if cancelled {
            if none_left && purpose == Purpose::Practice {
                let flushing = self
                    .practice
                    .as_ref()
                    .is_some_and(|p| p.flush_deadline.is_some());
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

    pub(super) fn on_level(&mut self, gen: u64, speaker: Speaker, rms: f32) {
        if !self.listen.as_ref().is_some_and(|s| s.gen == gen) {
            return;
        }
        let rms = rms.clamp(0.0, 1.0);
        if speaker == Speaker::Interviewer && rms >= SILENCE_RMS {
            if let Some(s) = self.listen.as_mut() {
                s.heard = true;
            }
        }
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

    /// True when the interviewer's audio has been pure silence since the session began, which
    /// usually means system-audio capture is blocked (or nothing has played yet). Reported only
    /// when the user asks for an answer: on Windows idle loopback is always silent, so warning
    /// unprompted would be a false alarm.
    pub(super) fn system_audio_silent(&self) -> bool {
        self.listen.as_ref().is_some_and(|s| s.silent && !s.heard)
    }

    fn listen_is_practice(&self) -> bool {
        self.practice.is_some()
    }

    pub(super) fn on_transcript(&mut self, gen: u64, speaker: Speaker, event: TranscriptionEvent) {
        let live = self.listen.as_ref().is_some_and(|s| s.gen == gen);
        if !live && !(self.retired.contains(&gen) && !self.listen_is_practice()) {
            return; // late output of a cancelled or replaced session
        }
        if !live
            && !matches!(
                event,
                TranscriptionEvent::Partial { .. } | TranscriptionEvent::Final { .. }
            )
        {
            return;
        }
        match &event {
            TranscriptionEvent::Reconnecting { attempt } => {
                tracing::info!(attempt, ?speaker, "transcription reconnecting");
                self.emit(EngineEvent::Reconnecting {
                    speaker,
                    attempt: *attempt,
                });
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
        let prefs = self.prefs();
        // Dictated maths becomes LaTeX in final text only; partials keep the raw words.
        let event = match event {
            TranscriptionEvent::Final { item_id, text } if prefs.spoken_math => {
                TranscriptionEvent::Final {
                    item_id,
                    text: crate::transcript::math::normalise(&text),
                }
            }
            other => other,
        };
        let Some(turn) = self
            .buffer
            .accept(speaker, &event, wall_ms(), &prefs.language)
        else {
            return;
        };
        let in_practice = self.practice.is_some();
        if in_practice || prefs.show_captions {
            self.emit(EngineEvent::Caption(turn.clone()));
        }
        match (&mut self.practice, speaker) {
            (Some(p), Speaker::Candidate) => practice_mode::upsert_turn(&mut p.turns, &turn),
            (None, Speaker::Interviewer) => self.assembler.accept(&turn, self.mono_ms()),
            _ => {}
        }
    }

    pub(super) fn on_timer(&mut self) {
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
            self.spoken_since_answer = true;
            let auto = self.prefs().auto_answer;
            if auto
                && self.answer.is_none()
                && self
                    .listen
                    .as_ref()
                    .is_some_and(|s| s.purpose == Purpose::Live && s.ready)
                && QuestionAssembler::looks_like_question(&q)
            {
                let with_images = !self.images.is_empty();
                self.start_answer(q, with_images, true);
            }
        }
    }
}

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
            let _ = tx.send(Msg::SpeakerEnded {
                gen,
                speaker,
                error: Some(e),
            });
            return;
        }
    };
    let _ = tx.send(Msg::SpeakerReady { gen });
    let tap_tx = tx.clone();
    let mut silent = 0u32;
    let tapped = stream
        .map(move |f: AudioFrame| {
            let _ = tap_tx.send(Msg::Level {
                gen,
                speaker,
                rms: f.rms,
            });
            if speaker == Speaker::Interviewer {
                if f.rms < SILENCE_RMS {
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
        if tx
            .send(Msg::Transcript {
                gen,
                speaker,
                event,
            })
            .is_err()
        {
            return;
        }
    }
    let _ = tx.send(Msg::SpeakerEnded {
        gen,
        speaker,
        error: None,
    });
}
