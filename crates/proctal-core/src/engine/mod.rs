//! Session engine actor (A1b). Implements the Engine API documented at the end of contracts.rs.
//!
//! One tokio task owns all session state. `perform` only enqueues a message, so it never
//! blocks or panics; background work (audio + transcription per speaker, answer
//! streaming, practice generation/scoring, the practice timer, image decoding) runs in
//! spawned tasks that all hang off one `CancellationToken` tree and report back through
//! the same mailbox.
//!
//! Phases: `Idle -> Connecting -> Listening -> Answering` (back to `Listening`, or `Idle`
//! if not listening) and `Practice(Asking -> Answering -> Scoring -> Feedback)`.

mod actor;
pub mod images;

use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::{EngineDeps, EngineOutputs, Levels, SessionPhase, UserAction};

pub use actor::{LEVEL_INTERVAL_MS, STREAM_COALESCE_MS};

/// Capacity of the event channel to the UI.
pub const EVENT_CAPACITY: usize = 4096;

pub struct Engine {
    tx: mpsc::UnboundedSender<actor::Msg>,
    root: CancellationToken,
}

impl Engine {
    /// Spawns the actor on the current tokio runtime (must be called inside one).
    pub fn new(deps: EngineDeps) -> (Engine, EngineOutputs) {
        Self::new_on(&tokio::runtime::Handle::current(), deps)
    }

    /// Spawns the actor on `runtime`; callable from any thread.
    pub fn new_on(runtime: &tokio::runtime::Handle, deps: EngineDeps) -> (Engine, EngineOutputs) {
        let (tx, rx) = mpsc::unbounded_channel();
        let (events_tx, events_rx) = mpsc::channel(EVENT_CAPACITY);
        let (phase_tx, phase_rx) = watch::channel(SessionPhase::Idle);
        let (levels_tx, levels_rx) = watch::channel(Levels::default());
        let root = CancellationToken::new();
        let actor = actor::Actor::new(
            deps,
            tx.clone(),
            events_tx,
            phase_tx,
            levels_tx,
            root.clone(),
        );
        runtime.spawn(actor.run(rx));
        (
            Engine { tx, root },
            EngineOutputs {
                phase: phase_rx,
                levels: levels_rx,
                events: events_rx,
            },
        )
    }

    /// Non-blocking; never panics. Actions sent after `shutdown` are dropped.
    pub fn perform(&self, action: UserAction) {
        let _ = self.tx.send(actor::Msg::Action(action));
    }

    /// Cancels everything (audio, transcription, answers) and stops the actor.
    pub fn shutdown(&self) {
        self.root.cancel();
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.root.cancel();
    }
}
