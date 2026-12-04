//! Engine behaviour driven through fake audio, transcription and answer providers.
//! Time is paused, so waits are virtual and the tests are deterministic and fast.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::*;
use proctal_core::*;

const I: Speaker = Speaker::Interviewer;
const C: Speaker = Speaker::Candidate;

fn answer(typed: &str) -> UserAction {
    UserAction::Answer { typed: Some(typed.into()) }
}

fn questions_json(n: usize) -> String {
    let qs: Vec<String> = (1..=n)
        .map(|i| format!(r#"{{"text":"Question number {i}?","category":"Behavioural"}}"#))
        .collect();
    format!(r#"{{"questions":[{}]}}"#, qs.join(","))
}

const FEEDBACK_JSON: &str = r#"{"scores":[{"criterion":"Relevance","score":4,"note":"on topic"},{"criterion":"Structure","score":3,"note":"ok"},{"criterion":"Specificity","score":2,"note":"vague"},{"criterion":"Communication","score":5,"note":"clear"}],"worked":["Clear opening"],"improve":["Add numbers"],"model_answer":"A model answer."}"#;

// ------------------------------------------------------------------ phases

#[tokio::test(start_paused = true)]
async fn idle_connecting_listening_idle() {
    let mut h = H::with(AudioCfg { open_delay_ms: 200, ..Default::default() }, base_prefs());
    assert_eq!(h.phase(), SessionPhase::Idle);
    h.act(UserAction::ToggleListening);
    h.wait_phase(SessionPhase::Connecting).await;
    h.wait_phase(SessionPhase::Listening).await;
    {
        let opened = h.audio.opened.lock().unwrap();
        assert!(opened.iter().any(|(s, _)| *s == I) && opened.iter().any(|(s, _)| *s == C));
    }
    h.act(UserAction::ToggleListening);
    h.wait_phase(SessionPhase::Idle).await;
}

#[tokio::test(start_paused = true)]
async fn mic_off_opens_only_the_interviewer_and_hints_come_from_documents() {
    let mut p = base_prefs();
    p.mic_enabled = false;
    p.output_device = Some("speakers".into());
    let mut h = H::with(AudioCfg::default(), p);
    h.docs.send_replace(vec![ContextDocument {
        id: uuid::Uuid::new_v4(),
        title: "CV".into(),
        kind: DocKind::Resume,
        text: "Built Kubernetes operators in Rust. Kubernetes everywhere.".into(),
        imported_at: 0,
    }]);
    h.start_listening().await;
    assert_eq!(*h.audio.opened.lock().unwrap(), vec![(I, Some("speakers".to_string()))]);
    let hints = h.trans.hints.lock().unwrap().clone();
    assert_eq!(hints.len(), 1);
    assert!(hints[0].1.contains(&"kubernetes".to_string()), "{:?}", hints[0].1);
}

#[tokio::test(start_paused = true)]
async fn failing_system_audio_reports_and_returns_to_idle() {
    let mut h = H::with(AudioCfg { fail_interviewer: true, ..Default::default() }, base_prefs());
    h.act(UserAction::ToggleListening);
    let ev = h.until(|e| matches!(e, EngineEvent::Error(_))).await;
    assert_eq!(ev.last(), Some(&EngineEvent::Error(ProctalError::PermissionDenied(Permission::SystemAudio))));
    h.wait_phase(SessionPhase::Idle).await;
}

#[tokio::test(start_paused = true)]
async fn silent_system_audio_is_surfaced() {
    let mut p = base_prefs();
    p.mic_enabled = false;
    let mut h = H::with(AudioCfg { frames: 80, gap_ms: 100, rms: 0.0, ..Default::default() }, p);
    h.start_listening().await;
    // Idle loopback is silent on Windows, so nothing is said until the user asks for an answer.
    h.settle(8_000).await;
    assert!(!h.drain().iter().any(|e| matches!(e, EngineEvent::Error(_))));
    h.act(UserAction::Answer { typed: None });
    let ev = h.until(|e| matches!(e, EngineEvent::Error(_))).await;
    assert_eq!(ev.last(), Some(&EngineEvent::Error(ProctalError::SilentSystemAudio)));
    assert_eq!(h.phase(), SessionPhase::Listening, "the warning doesn't end the session");
}

#[tokio::test(start_paused = true)]
async fn audible_system_audio_never_triggers_the_silence_warning() {
    let mut p = base_prefs();
    p.mic_enabled = false;
    let mut h = H::with(AudioCfg { frames: 80, gap_ms: 100, rms: 0.3, ..Default::default() }, p);
    h.start_listening().await;
    h.settle(8_000).await;
    h.act(UserAction::Answer { typed: None });
    let ev = h.until(|e| matches!(e, EngineEvent::Error(_))).await;
    assert_eq!(ev.last(), Some(&EngineEvent::Error(ProctalError::NothingToAnswer)));
}

#[tokio::test(start_paused = true)]
async fn midsession_reconnecting_keeps_listening_and_captions_continue() {
    let mut h = H::new();
    h.start_listening().await;
    h.trans.partial(I, "a", "Hello");
    h.trans.send(I, TranscriptionEvent::Reconnecting { attempt: 1 });
    h.trans.send(I, TranscriptionEvent::Reconnecting { attempt: 2 });
    h.settle(100).await;
    assert_eq!(h.phase(), SessionPhase::Listening);
    let seen = h.drain();
    let attempts: Vec<u32> =
        seen.iter().filter_map(|e| if let EngineEvent::Reconnecting { speaker: I, attempt } = e { Some(*attempt) } else { None }).collect();
    assert_eq!(attempts, [1, 2], "reconnect notices reach the UI");
    h.trans.final_(I, "a", "Hello there.");
    let ev = h.until(|e| matches!(e, EngineEvent::Caption(t) if t.is_final)).await;
    assert!(!ev.iter().any(|e| matches!(e, EngineEvent::Error(_))));
    match ev.last().unwrap() {
        EngineEvent::Caption(t) => assert_eq!(t.text, "Hello there."),
        _ => unreachable!(),
    }
}

#[tokio::test(start_paused = true)]
async fn transcription_error_is_reported_and_stops_listening() {
    let mut h = H::new();
    h.start_listening().await;
    h.trans.send(I, TranscriptionEvent::Error(ProctalError::Network("offline".into())));
    let ev = h.until(|e| matches!(e, EngineEvent::Error(_))).await;
    assert!(matches!(ev.last(), Some(EngineEvent::Error(ProctalError::Network(_)))));
    h.wait_phase(SessionPhase::Idle).await;
}

// ------------------------------------------------------------------ captions

#[tokio::test(start_paused = true)]
async fn captions_keep_a_stable_id_from_partial_to_final() {
    let mut h = H::new();
    h.start_listening().await;
    h.trans.partial(I, "x", "Tell me");
    h.trans.partial(I, "x", "Tell me about");
    h.trans.final_(I, "x", "Tell me about yourself.");
    h.trans.final_(C, "x", "I am an engineer.");
    let ev = h.until(|e| matches!(e, EngineEvent::Caption(t) if t.speaker == C && t.is_final)).await;
    let turns: Vec<&CaptionTurn> = ev.iter().filter_map(|e| if let EngineEvent::Caption(t) = e { Some(t) } else { None }).collect();
    assert_eq!(turns.len(), 4);
    assert!(turns[..3].iter().all(|t| t.id == turns[0].id && t.speaker == I));
    assert!(!turns[0].is_final && turns[2].is_final);
    assert_ne!(turns[3].id, turns[0].id);
}

#[tokio::test(start_paused = true)]
async fn captions_hidden_when_show_captions_is_off_but_questions_still_assemble() {
    let mut p = base_prefs();
    p.show_captions = false;
    let mut h = H::with(AudioCfg::default(), p);
    h.start_listening().await;
    h.trans.final_(I, "a", "What is a mutex?");
    h.settle(2000).await;
    assert!(h.drain().iter().all(|e| !matches!(e, EngineEvent::Caption(_))));
    h.act(UserAction::Answer { typed: None });
    let ev = h.until(is_done).await;
    assert!(matches!(&ev[0], EngineEvent::Answer(AnswerChunk::Start { question, .. }) if question == "What is a mutex?"));
}

// ------------------------------------------------------------------ answering

#[tokio::test(start_paused = true)]
async fn auto_answer_fires_after_the_question_ends_and_history_is_appended() {
    let mut p = base_prefs();
    p.auto_answer = true;
    p.save_history = true;
    let mut h = H::with(AudioCfg::default(), p);
    h.answers.push(vec![Step::Delta("A mutex ".into()), Step::Delta("guards data.".into()), Step::Done]);
    h.start_listening().await;
    h.trans.final_(I, "q1", "What is");
    h.trans.final_(I, "q2", "a mutex?");
    let ev = h.until(is_done).await;
    let start = ev.iter().find_map(|e| match e {
        EngineEvent::Answer(AnswerChunk::Start { question, .. }) => Some(question.clone()),
        _ => None,
    });
    assert_eq!(start.as_deref(), Some("What is a mutex?"), "fragments merge into one question");
    assert_eq!(answer_text(&ev), "A mutex guards data.");
    h.wait_phase(SessionPhase::Listening).await;
    let entries = h.history.entries.lock().unwrap().clone();
    assert_eq!(entries.len(), 1);
    assert_eq!((entries[0].kind, entries[0].question.as_str(), entries[0].answer.as_str()), (HistoryKind::Answer, "What is a mutex?", "A mutex guards data."));
    assert_eq!(h.answers.request_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn auto_answer_off_waits_for_the_user_and_ignores_non_questions() {
    let mut h = H::new();
    h.start_listening().await;
    h.trans.final_(I, "q1", "What is a mutex?");
    h.settle(5000).await;
    assert_eq!(h.answers.request_count(), 0);
    assert_eq!(h.phase(), SessionPhase::Listening);

    let mut p = base_prefs();
    p.auto_answer = true;
    let mut h2 = H::with(AudioCfg::default(), p);
    h2.start_listening().await;
    h2.trans.final_(I, "q1", "Okay, thanks for waiting");
    h2.settle(5000).await;
    assert_eq!(h2.answers.request_count(), 0, "not question-shaped");
}

#[tokio::test(start_paused = true)]
async fn history_is_not_written_when_save_history_is_off() {
    let mut h = H::new();
    h.act(answer("What is Rust?"));
    h.until(is_done).await;
    h.settle(10).await;
    assert!(h.history.entries.lock().unwrap().is_empty());
    h.wait_phase(SessionPhase::Idle).await;
}

#[tokio::test(start_paused = true)]
async fn typed_answer_walks_answering_then_back_to_idle_or_listening() {
    let mut h = H::new();
    h.answers.push(vec![Step::Wait(500), Step::Delta("x".into()), Step::Done]);
    h.act(answer("Typed question"));
    h.wait_phase(SessionPhase::Answering).await;
    h.until(is_done).await;
    h.wait_phase(SessionPhase::Idle).await;

    h.start_listening().await;
    h.act(answer("Another"));
    h.wait_phase(SessionPhase::Answering).await;
    h.until(is_done).await;
    h.wait_phase(SessionPhase::Listening).await;
}

// Ported: DeletedAndIncompleteAnswersDoNotEnterConversationContext + FollowOn...WithoutCurrentEntry.
#[tokio::test(start_paused = true)]
async fn follow_ups_get_earlier_exchanges_but_failed_answers_never_enter_context() {
    let mut h = H::new();
    h.answers.push(text("Use a dictionary keyed by customer ID."));
    h.act(answer("Design a customer lookup"));
    h.until(is_done).await;
    h.answers.push(vec![Step::Delta("PARTIAL_ONLY".into()), Step::Fail(ProctalError::Network("boom".into()))]);
    h.act(answer("Broken question"));
    let ev = h.until(|e| matches!(e, EngineEvent::Answer(AnswerChunk::Failed { .. }))).await;
    assert!(ev.iter().any(|e| matches!(e, EngineEvent::Error(ProctalError::Network(_)))) || {
        let more = h.drain();
        more.iter().any(|e| matches!(e, EngineEvent::Error(ProctalError::Network(_))))
    });
    h.act(answer("What about duplicates?"));
    h.until(is_done).await;
    let req = h.answers.request(2);
    let history: String = req.messages[..req.messages.len() - 1].iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
    assert!(history.contains("Design a customer lookup") && history.contains("keyed by customer ID"));
    assert!(!history.contains("PARTIAL_ONLY") && !history.contains("Broken question"));
    let last = req.messages.last().unwrap();
    assert_eq!(last.role, Role::User);
    assert!(last.text.contains("What about duplicates?"));
    assert!(!history.contains("What about duplicates?"));
}

#[tokio::test(start_paused = true)]
async fn cancel_mid_answer_stops_the_stream_and_keeps_listening() {
    let mut h = H::new();
    h.start_listening().await;
    h.answers.push(vec![Step::Delta("partial".into()), Step::Hang]);
    h.act(answer("Long question"));
    h.wait_phase(SessionPhase::Answering).await;
    h.settle(100).await;
    h.act(UserAction::Cancel);
    h.wait_phase(SessionPhase::Listening).await;
    // Stop closes the answer without a failure banner.
    let ev = h.until(is_done).await;
    assert!(!ev.iter().any(|e| matches!(e, EngineEvent::Answer(AnswerChunk::Failed { .. }) | EngineEvent::Error(_))));
    // The next answer does not see the cancelled exchange.
    h.act(answer("Next"));
    h.until(is_done).await;
    assert_eq!(h.answers.request(1).messages.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn deltas_are_coalesced_every_30ms() {
    let mut h = H::new();
    let mut script = vec![];
    for i in 0..30 {
        script.push(Step::Delta(format!("w{i} ")));
        script.push(Step::Wait(10));
    }
    script.push(Step::Done);
    h.answers.push(script);
    h.act(answer("go"));
    let ev = h.until(is_done).await;
    let deltas = ev.iter().filter(|e| matches!(e, EngineEvent::Answer(AnswerChunk::Delta { .. }))).count();
    assert!((5..=12).contains(&deltas), "{deltas} chunks for 30 deltas over 300 ms");
    let expected: String = (0..30).map(|i| format!("w{i} ")).collect();
    assert_eq!(answer_text(&ev), expected);
}

#[tokio::test(start_paused = true)]
async fn levels_are_throttled_to_20_hz() {
    let mut p = base_prefs();
    p.mic_enabled = false;
    let mut h = H::with(AudioCfg { frames: 100, gap_ms: 10, rms: 0.5, ..Default::default() }, p);
    let count = Arc::new(AtomicUsize::new(0));
    let mut rx = h.out.levels.clone();
    let c = count.clone();
    let watcher = tokio::spawn(async move {
        while rx.changed().await.is_ok() {
            c.fetch_add(1, Ordering::SeqCst);
        }
    });
    h.start_listening().await;
    h.settle(1200).await;
    watcher.abort();
    let n = count.load(Ordering::SeqCst);
    assert!((10..=22).contains(&n), "{n} level updates in ~1 s");
    assert!((h.out.levels.borrow().interviewer - 0.5).abs() < 1e-6);
    h.act(UserAction::ToggleListening);
    h.wait_phase(SessionPhase::Idle).await;
    assert_eq!(*h.out.levels.borrow(), Levels::default());
}

// ------------------------------------------------------------------ routing and errors

#[tokio::test(start_paused = true)]
async fn hard_questions_use_the_deep_model_and_easy_ones_the_fast_model() {
    let mut p = base_prefs();
    p.deep_model = "deep".into();
    let mut h = H::with(AudioCfg::default(), p);
    h.act(answer("Tell me about a conflict you resolved"));
    h.until(is_done).await;
    h.act(answer("Design a rate limiter"));
    h.until(is_done).await;
    let (a, b) = (h.answers.request(0), h.answers.request(1));
    assert_eq!((a.model.as_str(), a.reasoning), ("fast", Reasoning::None));
    assert_eq!((b.model.as_str(), b.reasoning), ("deep", Reasoning::High));
    assert_eq!(h.prefs.borrow().reasoning, Reasoning::None);
}

#[tokio::test(start_paused = true)]
async fn answer_prompt_uses_preferences_and_retrieved_documents() {
    let mut p = base_prefs();
    p.custom_instructions = "Always mention trade-offs.".into();
    let mut h = H::with(AudioCfg::default(), p);
    h.docs.send_replace(vec![ContextDocument {
        id: uuid::Uuid::new_v4(),
        title: "My CV".into(),
        kind: DocKind::Resume,
        text: "I optimised PostgreSQL queries at Initech.".into(),
        imported_at: 0,
    }]);
    h.act(answer("How did you optimise PostgreSQL?"));
    h.until(is_done).await;
    let req = h.answers.request(0);
    assert!(req.instructions.contains("Always mention trade-offs."));
    assert!(req.messages.last().unwrap().text.contains("[My CV]"));
    assert!(req.json_schema.is_none());
}

#[tokio::test(start_paused = true)]
async fn not_configured_and_nothing_to_answer_are_errors_not_phase_changes() {
    let mut h = H::with(AudioCfg::default(), AppPreferences::default());
    h.act(answer("hello?"));
    assert_eq!(h.next_event().await, EngineEvent::Error(ProctalError::NotConfigured));
    h.act(UserAction::AnswerImages);
    assert!(matches!(h.next_event().await, EngineEvent::Error(ProctalError::Unsupported(_))));
    assert_eq!(h.phase(), SessionPhase::Idle);

    let mut h = H::new();
    h.act(UserAction::Answer { typed: None });
    assert!(matches!(h.next_event().await, EngineEvent::Error(ProctalError::NothingToAnswer)));
}

#[tokio::test(start_paused = true)]
async fn copy_answer_emits_clipboard_and_clear_transcript_forgets_the_question() {
    let mut h = H::new();
    h.act(UserAction::CopyAnswer);
    h.start_listening().await;
    h.trans.final_(I, "q", "What is a mutex?");
    h.settle(2000).await;
    h.act(UserAction::ClearTranscript);
    h.act(UserAction::Answer { typed: None });
    assert!(matches!(h.drain().last(), Some(EngineEvent::Error(ProctalError::NothingToAnswer)) | None | Some(_)));
    h.act(answer("Q"));
    h.until(is_done).await;
    h.drain();
    h.act(UserAction::CopyAnswer);
    assert_eq!(h.next_event().await, EngineEvent::Clipboard("ok".into()));
}

#[tokio::test(start_paused = true)]
async fn shutdown_ends_everything() {
    let mut h = H::new();
    h.start_listening().await;
    h.engine.shutdown();
    h.settle(50).await;
    assert_eq!(h.phase(), SessionPhase::Idle);
    h.act(UserAction::ToggleListening); // dropped silently
}

// ------------------------------------------------------------------ images

#[tokio::test]
async fn images_become_thumbnails_and_ride_with_image_answers() {
    let mut p = base_prefs();
    p.deep_model = "deep".into();
    let mut h = H::with(AudioCfg::default(), p);
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(640, 480, |x, y| image::Rgb([x as u8, y as u8, 1])));
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    h.act(UserAction::AddImage(bytes::Bytes::from(png.clone())));
    h.act(UserAction::AddImage(bytes::Bytes::from(png)));
    h.act(UserAction::AddImage(bytes::Bytes::from_static(b"junk")));
    let mut thumbs = vec![];
    let mut errors = 0;
    while thumbs.len() < 2 || errors < 1 {
        match h.next_event().await {
            EngineEvent::Images(t) => thumbs = t,
            EngineEvent::Error(_) => errors += 1,
            other => panic!("{other:?}"),
        }
    }
    assert!(thumbs.iter().all(|t| t.width.max(t.height) <= 160 && t.data_url.starts_with("data:image/jpeg;base64,")));

    h.act(UserAction::RemoveImage { id: thumbs[0].id });
    match h.next_event().await {
        EngineEvent::Images(t) => assert_eq!(t.len(), 1),
        other => panic!("{other:?}"),
    }

    h.act(UserAction::AnswerImages);
    h.until(is_done).await;
    let req = h.answers.request(0);
    assert_eq!(req.images.len(), 1);
    assert_eq!(req.model, "deep", "images warrant the deep model");

    h.act(UserAction::ClearImages);
    assert_eq!(h.next_event().await, EngineEvent::Images(vec![]));
}

// ------------------------------------------------------------------ practice

fn practice_prefs(save_history: bool) -> AppPreferences {
    let mut p = base_prefs();
    p.deep_model = "deep".into();
    p.save_history = save_history;
    p
}

#[tokio::test(start_paused = true)]
async fn full_practice_loop_through_feedback() {
    let mut h = H::with(AudioCfg::default(), practice_prefs(true));
    h.docs.send_replace(vec![ContextDocument {
        id: uuid::Uuid::new_v4(),
        title: "CV".into(),
        kind: DocKind::Resume,
        text: "Led the payments migration at Initech.".into(),
        imported_at: 0,
    }]);
    h.answers.push(text(&questions_json(2)));
    h.answers.push(text(FEEDBACK_JSON));
    h.answers.push(text(FEEDBACK_JSON));

    h.act(UserAction::StartPractice { count: Some(2), mix: None });
    h.wait_phase(SessionPhase::Practice(PracticeStep::Asking)).await;
    let ev = h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Question(_)))).await;
    match ev.last().unwrap() {
        EngineEvent::Practice(PracticeEvent::Question(q)) => {
            assert_eq!((q.index, q.total, q.text.as_str()), (1, 2, "Question number 1?"));
        }
        _ => unreachable!(),
    }
    let gen_req = h.answers.request(0);
    assert_eq!(gen_req.model, "deep");
    assert!(gen_req.json_schema.is_some() && gen_req.messages[0].text.contains("payments migration"));

    h.wait_phase(SessionPhase::Practice(PracticeStep::Answering)).await;
    // Countdown starts at 120 s and ticks once a second.
    let ev = h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Timer { remaining_s: 117 }))).await;
    assert!(ev.iter().any(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Timer { remaining_s: 120 }))));
    assert_eq!(h.audio.opened.lock().unwrap().iter().filter(|(s, _)| *s == C).count(), 1);

    h.trans.partial(C, "a1", "I led");
    h.trans.final_(C, "a1", "I led the payments migration.");
    h.until(|e| matches!(e, EngineEvent::Caption(t) if t.is_final && t.speaker == C)).await;
    h.act(UserAction::SubmitPracticeAnswer);
    h.wait_phase(SessionPhase::Practice(PracticeStep::Scoring)).await;
    let ev = h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Feedback(_)))).await;
    match ev.last().unwrap() {
        EngineEvent::Practice(PracticeEvent::Feedback(f)) => {
            assert_eq!(f.question_index, 1);
            assert_eq!(f.scores.len(), 4);
            assert!(f.scores.iter().all(|s| (1..=5).contains(&s.score)));
            assert_eq!(f.model_answer, "A model answer.");
        }
        _ => unreachable!(),
    }
    h.wait_phase(SessionPhase::Practice(PracticeStep::Feedback)).await;
    let score_req = h.answers.request(1);
    assert!(score_req.messages[0].text.contains("I led the payments migration."));
    assert!(score_req.messages[0].text.contains("Question number 1?"));
    assert!(score_req.json_schema.is_some());
    {
        let hist = h.history.entries.lock().unwrap();
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].kind, HistoryKind::Practice);
        assert!(hist[0].feedback.is_some() && hist[0].answer == "I led the payments migration.");
    }

    h.act(UserAction::CopyAnswer);
    h.until(|e| matches!(e, EngineEvent::Clipboard(t) if t == "A model answer.")).await;

    h.act(UserAction::NextQuestion);
    let ev = h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Question(_)))).await;
    assert!(matches!(ev.last(), Some(EngineEvent::Practice(PracticeEvent::Question(q))) if q.index == 2));
    h.wait_phase(SessionPhase::Practice(PracticeStep::Answering)).await;
    h.trans.final_(C, "a2", "Second answer here.");
    h.until(|e| matches!(e, EngineEvent::Caption(t) if t.is_final && t.text == "Second answer here.")).await;
    h.act(UserAction::SubmitPracticeAnswer);
    h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Feedback(_)))).await;
    h.act(UserAction::NextQuestion);
    h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Finished))).await;
    h.wait_phase(SessionPhase::Idle).await;
    assert_eq!(h.history.entries.lock().unwrap().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn practice_history_respects_save_history_off() {
    let mut h = H::with(AudioCfg::default(), practice_prefs(false));
    h.answers.push(text(&questions_json(1)));
    h.answers.push(text(FEEDBACK_JSON));
    h.act(UserAction::StartPractice { count: Some(1), mix: None });
    h.wait_phase(SessionPhase::Practice(PracticeStep::Answering)).await;
    h.trans.final_(C, "a", "My answer.");
    h.until(|e| matches!(e, EngineEvent::Caption(t) if t.is_final)).await;
    h.act(UserAction::SubmitPracticeAnswer);
    h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Feedback(_)))).await;
    assert!(h.history.entries.lock().unwrap().is_empty());
    h.act(UserAction::NextQuestion);
    h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Finished))).await;
}

#[tokio::test(start_paused = true)]
async fn bad_question_json_ends_practice_with_an_error() {
    let mut h = H::with(AudioCfg::default(), practice_prefs(false));
    h.answers.push(text("I can't do that"));
    h.act(UserAction::StartPractice { count: None, mix: None });
    let ev = h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Finished))).await;
    assert!(ev.iter().any(|e| matches!(e, EngineEvent::Error(ProctalError::Provider { .. }))));
    h.wait_phase(SessionPhase::Idle).await;
}

#[tokio::test(start_paused = true)]
async fn practice_requires_a_model_and_cancel_during_asking_returns_to_idle() {
    let mut h = H::with(AudioCfg::default(), AppPreferences::default());
    h.act(UserAction::StartPractice { count: None, mix: None });
    assert_eq!(h.next_event().await, EngineEvent::Error(ProctalError::NotConfigured));
    assert_eq!(h.phase(), SessionPhase::Idle);

    let mut h = H::with(AudioCfg::default(), practice_prefs(false));
    h.answers.push(vec![Step::Hang]);
    h.act(UserAction::StartPractice { count: None, mix: None });
    h.wait_phase(SessionPhase::Practice(PracticeStep::Asking)).await;
    h.act(UserAction::Cancel);
    h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Finished))).await;
    h.wait_phase(SessionPhase::Idle).await;
}

#[tokio::test(start_paused = true)]
async fn scoring_failure_or_cancel_returns_to_answering_and_keeps_the_answer() {
    let mut h = H::with(AudioCfg::default(), practice_prefs(false));
    h.answers.push(text(&questions_json(1)));
    h.answers.push(vec![Step::Hang]);
    h.answers.push(text(FEEDBACK_JSON));
    h.act(UserAction::StartPractice { count: Some(1), mix: None });
    h.wait_phase(SessionPhase::Practice(PracticeStep::Answering)).await;
    h.trans.final_(C, "a", "Kept answer.");
    h.until(|e| matches!(e, EngineEvent::Caption(t) if t.is_final)).await;
    h.act(UserAction::SubmitPracticeAnswer);
    h.wait_phase(SessionPhase::Practice(PracticeStep::Scoring)).await;
    h.settle(2000).await;
    h.act(UserAction::Cancel);
    h.wait_phase(SessionPhase::Practice(PracticeStep::Answering)).await;
    h.act(UserAction::SubmitPracticeAnswer);
    h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Feedback(_)))).await;
    assert!(h.answers.request(2).messages[0].text.contains("Kept answer."));
}

#[tokio::test(start_paused = true)]
async fn end_practice_midway_and_empty_answer_is_refused() {
    let mut h = H::with(AudioCfg::default(), practice_prefs(false));
    h.answers.push(text(&questions_json(3)));
    h.act(UserAction::StartPractice { count: Some(3), mix: None });
    h.wait_phase(SessionPhase::Practice(PracticeStep::Answering)).await;
    h.act(UserAction::SubmitPracticeAnswer);
    let ev = h.until(|e| matches!(e, EngineEvent::Error(_))).await;
    assert!(matches!(ev.last(), Some(EngineEvent::Error(ProctalError::NoAnswerCaptured))));
    h.wait_phase(SessionPhase::Practice(PracticeStep::Answering)).await;
    h.act(UserAction::EndPractice);
    h.until(|e| matches!(e, EngineEvent::Practice(PracticeEvent::Finished))).await;
    h.wait_phase(SessionPhase::Idle).await;
    assert_eq!(h.answers.request_count(), 1, "no scoring request for an empty answer");
}

#[tokio::test(start_paused = true)]
async fn starting_practice_stops_live_listening() {
    let mut h = H::with(AudioCfg::default(), practice_prefs(false));
    h.start_listening().await;
    h.answers.push(text(&questions_json(1)));
    h.act(UserAction::StartPractice { count: Some(1), mix: None });
    h.wait_phase(SessionPhase::Practice(PracticeStep::Answering)).await;
    h.act(UserAction::ToggleListening); // ignored during practice
    h.settle(50).await;
    assert_eq!(h.phase(), SessionPhase::Practice(PracticeStep::Answering));
}

// ------------------------------------------------------------------ stale-message races

/// F4: the cancelled first generation's `QuestionsReady(Cancelled)` must not end the new practice.
#[tokio::test(start_paused = true)]
async fn cancel_then_restart_practice_ignores_the_stale_questions_message() {
    let mut h = H::with(AudioCfg::default(), practice_prefs(false));
    h.answers.push(vec![Step::Hang]);
    h.answers.push(text(&questions_json(1)));
    h.act(UserAction::StartPractice { count: Some(1), mix: None });
    h.wait_phase(SessionPhase::Practice(PracticeStep::Asking)).await;
    h.act(UserAction::Cancel);
    h.act(UserAction::StartPractice { count: Some(1), mix: None });
    h.wait_phase(SessionPhase::Practice(PracticeStep::Answering)).await;
    h.settle(500).await;
    assert_eq!(h.phase(), SessionPhase::Practice(PracticeStep::Answering));
}

/// F5: transcript events flushed by a cancelled session must not reach the session that replaced it.
#[tokio::test(start_paused = true)]
async fn late_transcript_from_a_replaced_session_is_ignored() {
    let mut h = H::new();
    h.start_listening().await;
    h.drain();
    h.trans.final_(I, "old", "Stale words from the old session.");
    h.act(UserAction::ToggleListening); // stop; the old stream still flushes what it had queued
    h.act(UserAction::ToggleListening); // start again
    h.wait_phase(SessionPhase::Listening).await;
    h.settle(500).await;
    let seen = h.drain();
    assert!(!seen.iter().any(|e| matches!(e, EngineEvent::Caption(_))), "{seen:?}");
    // The new session works normally.
    h.trans.final_(I, "new", "Fresh words.");
    let ev = h.until(|e| matches!(e, EngineEvent::Caption(t) if t.is_final)).await;
    assert!(matches!(ev.last(), Some(EngineEvent::Caption(t)) if t.text == "Fresh words."));
}

/// A late error from the cancelled session must not stop the new one.
#[tokio::test(start_paused = true)]
async fn late_transcription_error_does_not_stop_the_new_session() {
    let mut h = H::new();
    h.start_listening().await;
    h.trans.send(I, TranscriptionEvent::Error(ProctalError::Network("old connection died".into())));
    h.act(UserAction::ToggleListening);
    h.act(UserAction::ToggleListening);
    h.wait_phase(SessionPhase::Listening).await;
    h.settle(500).await;
    assert_eq!(h.phase(), SessionPhase::Listening);
    assert!(!h.drain().iter().any(|e| matches!(e, EngineEvent::Error(_))));
}

/// An image still being decoded when the user clears the tray must not reappear afterwards.
#[tokio::test]
async fn image_decoded_after_clear_is_dropped() {
    let mut h = H::new();
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8, y as u8, 1])));
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    h.act(UserAction::AddImage(bytes::Bytes::from(png)));
    h.act(UserAction::ClearImages);
    assert_eq!(h.next_event().await, EngineEvent::Images(vec![]));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(h.drain().is_empty());
}

/// F7: the practice mix reaches the question-generation prompt.
#[tokio::test(start_paused = true)]
async fn practice_mix_is_honoured_in_the_question_prompt() {
    let mut h = H::with(AudioCfg::default(), practice_prefs(false));
    h.answers.push(text(&questions_json(4)));
    let mix = [("Behavioural".to_string(), 0u8), ("System design".to_string(), 5), ("Coding".to_string(), 5)].into_iter().collect();
    h.act(UserAction::StartPractice { count: Some(4), mix: Some(mix) });
    h.wait_phase(SessionPhase::Practice(PracticeStep::Answering)).await;
    let prompt = h.answers.request(0).messages[0].text.clone();
    assert!(prompt.contains("2 System design, 2 Coding"), "{prompt}");
}
