//! Fans the engine's outputs out to every subscribed `Channel` (several windows may
//! subscribe). A new subscriber immediately gets the current state replayed; channels whose
//! webview is gone are dropped on the next send.

use std::sync::{Arc, Mutex, MutexGuard};

use proctal_core::{
    AttachmentThumb, EngineEvent, EngineOutputs, Levels, PracticeEvent, PracticeFeedback,
    PracticeQuestion, SessionPhase,
};
use tauri::ipc::Channel;
use tauri::AppHandle;
use tauri_plugin_clipboard_manager::ClipboardExt;
use tokio::sync::watch;

use crate::images::ImageStore;

#[derive(Default)]
struct Cache {
    question: Option<PracticeQuestion>,
    timer: Option<u16>,
    feedback: Option<PracticeFeedback>,
    images: Option<Vec<AttachmentThumb>>,
}

impl Cache {
    fn observe(&mut self, e: &EngineEvent) {
        match e {
            EngineEvent::Practice(PracticeEvent::Question(q)) => {
                self.question = Some(q.clone());
                self.timer = None;
                self.feedback = None;
            }
            EngineEvent::Practice(PracticeEvent::Timer { remaining_s }) => {
                self.timer = Some(*remaining_s)
            }
            EngineEvent::Practice(PracticeEvent::Feedback(f)) => self.feedback = Some(f.clone()),
            EngineEvent::Practice(PracticeEvent::Finished) => {
                self.question = None;
                self.timer = None;
                self.feedback = None;
            }
            EngineEvent::Images(v) => self.images = Some(v.clone()),
            _ => {}
        }
    }

    fn replay(&self) -> Vec<EngineEvent> {
        let mut out = Vec::new();
        if let Some(v) = &self.images {
            out.push(EngineEvent::Images(v.clone()));
        }
        if let Some(q) = &self.question {
            out.push(EngineEvent::Practice(PracticeEvent::Question(q.clone())));
        }
        if let Some(t) = self.timer {
            out.push(EngineEvent::Practice(PracticeEvent::Timer {
                remaining_s: t,
            }));
        }
        if let Some(f) = &self.feedback {
            out.push(EngineEvent::Practice(PracticeEvent::Feedback(f.clone())));
        }
        out
    }
}

#[derive(Default)]
struct Subs {
    events: Vec<Channel<EngineEvent>>,
    phase: Vec<Channel<SessionPhase>>,
    levels: Vec<Channel<Levels>>,
    cache: Cache,
}

pub struct Hub {
    subs: Mutex<Subs>,
    phase_rx: watch::Receiver<SessionPhase>,
    levels_rx: watch::Receiver<Levels>,
    /// Full-size copies of the attached images (see `images.rs`).
    pub images: ImageStore,
}

fn send_all<T: Clone + serde::Serialize>(list: &mut Vec<Channel<T>>, v: &T)
where
    Channel<T>: Clone,
{
    list.retain(|c| c.send(v.clone()).is_ok());
}

impl Hub {
    /// Spawns the pump tasks.
    pub fn start(app: AppHandle, outputs: EngineOutputs) -> Arc<Hub> {
        let EngineOutputs {
            phase,
            levels,
            mut events,
        } = outputs;
        let hub = Arc::new(Hub {
            subs: Mutex::default(),
            phase_rx: phase.clone(),
            levels_rx: levels.clone(),
            images: ImageStore::default(),
        });

        let h = hub.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(e) = events.recv().await {
                if let EngineEvent::Clipboard(text) = e {
                    if let Err(err) = app.clipboard().write_text(text) {
                        tracing::warn!(error = %err, "clipboard write failed");
                    }
                    continue;
                }
                match &e {
                    EngineEvent::Images(v) => h.images.observe(v),
                    EngineEvent::Error(_) => h.images.clear_pending(),
                    _ => {}
                }
                let mut s = h.lock();
                s.cache.observe(&e);
                send_all(&mut s.events, &e);
            }
        });

        let h = hub.clone();
        let mut rx = phase;
        tauri::async_runtime::spawn(async move {
            while rx.changed().await.is_ok() {
                let v = *rx.borrow_and_update();
                send_all(&mut h.lock().phase, &v);
            }
        });

        let h = hub.clone();
        let mut rx = levels;
        tauri::async_runtime::spawn(async move {
            while rx.changed().await.is_ok() {
                let v = *rx.borrow_and_update();
                send_all(&mut h.lock().levels, &v);
            }
        });
        hub
    }

    fn lock(&self) -> MutexGuard<'_, Subs> {
        self.subs.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn subscribe_events(&self, ch: Channel<EngineEvent>) {
        let mut s = self.lock();
        for e in s.cache.replay() {
            if ch.send(e).is_err() {
                return;
            }
        }
        s.events.push(ch);
    }

    pub fn subscribe_phase(&self, ch: Channel<SessionPhase>) {
        let mut s = self.lock();
        if ch.send(*self.phase_rx.borrow()).is_ok() {
            s.phase.push(ch);
        }
    }

    pub fn subscribe_levels(&self, ch: Channel<Levels>) {
        let mut s = self.lock();
        if ch.send(*self.levels_rx.borrow()).is_ok() {
            s.levels.push(ch);
        }
    }
}
