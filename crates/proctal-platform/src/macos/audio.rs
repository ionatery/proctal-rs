//! Audio capture on macOS. `Interviewer` = Core Audio process tap, `Candidate` = input device.
//! One dedicated thread per stream owns the (non-`Send`) Core Audio objects, receives mono f32
//! chunks from the IO proc, and emits 24 kHz / 2400-sample frames into a bounded drop-oldest
//! queue exposed as a `Stream`.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::stream::BoxStream;
use proctal_core::contracts::*;

// VERIFY: the queue, `open_stream` and the framer moved to `crate::common` (not compiled on Windows).
use super::system;
use super::tap::{self, Ctx};
use crate::common::queue::{open_stream, Ready, Shared, FRAME_DUR};
use crate::common::resample::{zero_frame, Framer};

pub struct MacAudio;

/// No frame for this long on the tap: fill with zero frames so time keeps moving.
const GAP_AFTER: Duration = Duration::from_millis(200);
/// Exact zeros for this long on the tap = permission denied (or nothing playing).
const SILENT_AFTER: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(50);
const ALIVE_CHECK: Duration = Duration::from_secs(1);

const SYSTEM_DEVICE_ID: &str = "system";

// ---------------------------------------------------------------------------
// Factory
// ---------------------------------------------------------------------------

#[async_trait]
impl AudioSourceFactory for MacAudio {
    fn list_devices(&self, speaker: Speaker) -> Result<Vec<AudioDevice>> {
        match speaker {
            // The tap is global (all processes); there is nothing to choose.
            Speaker::Interviewer => Ok(vec![AudioDevice {
                id: SYSTEM_DEVICE_ID.into(),
                name: "All system audio".into(),
                is_default: true,
            }]),
            Speaker::Candidate => tap::list_input_devices(),
        }
    }

    async fn open(
        &self,
        speaker: Speaker,
        device: Option<String>,
    ) -> Result<BoxStream<'static, AudioFrame>> {
        if speaker == Speaker::Candidate {
            match system::mic_status() {
                PermissionStatus::Denied => {
                    return Err(ProctalError::PermissionDenied(Permission::Microphone))
                }
                PermissionStatus::NotDetermined => system::request_mic(),
                _ => {}
            }
        }
        open_stream(
            format!("proctal-capture-{speaker:?}"),
            move |shared, ready| capture_thread(speaker, device, shared, ready),
        )
        .await
    }
}

// ---------------------------------------------------------------------------
// Capture thread
// ---------------------------------------------------------------------------

fn signal(ready: &mut Option<Ready>, r: Result<()>) {
    if let Some(tx) = ready.take() {
        let _ = tx.send(r);
    }
}

fn capture_thread(
    speaker: Speaker,
    device: Option<String>,
    shared: &Shared,
    ready: Ready,
) -> std::result::Result<(), String> {
    let mut ready = Some(ready);
    let (tx, rx) = mpsc::channel::<Vec<f32>>();
    // Boxed: the IO proc keeps a raw pointer to it until the source is dropped below.
    let mut ctx = Box::new(Ctx { tx });

    let started = match speaker {
        Speaker::Interviewer => tap::start_system_tap(&mut ctx),
        Speaker::Candidate => tap::start_mic(
            device.as_deref().filter(|d| *d != SYSTEM_DEVICE_ID),
            &mut ctx,
        ),
    };
    let source = match started {
        Ok(s) => s,
        Err(e) => {
            let msg = e.to_string();
            signal(&mut ready, Err(e));
            return Err(msg);
        }
    };
    let mut framer = match Framer::new(speaker, source.sample_rate()) {
        Ok(f) => f,
        Err(msg) => {
            signal(&mut ready, Err(ProctalError::Device(msg.clone())));
            return Err(msg);
        }
    };

    let is_tap = speaker == Speaker::Interviewer;
    let began = Instant::now();
    let mut heard = !is_tap; // the mic is "ready" as soon as the device runs
    if heard {
        signal(&mut ready, Ok(()));
    }
    let mut last_emit = Instant::now();
    let mut last_alive = Instant::now();
    let mut outcome = Ok(());

    while !shared.should_stop() {
        match rx.recv_timeout(POLL) {
            Ok(mono) => {
                if !heard && mono.iter().any(|s| *s != 0.0) {
                    heard = true;
                    signal(&mut ready, Ok(()));
                }
                let frames = framer.push(&mono);
                if !frames.is_empty() {
                    last_emit = Instant::now();
                }
                for f in frames {
                    shared.push(f);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        if !heard && began.elapsed() >= SILENT_AFTER {
            if tap::other_process_is_playing() {
                // Something is audibly playing yet the tap is all zeros: permission denied.
                signal(&mut ready, Err(ProctalError::SilentSystemAudio));
                outcome = Err("system audio is silent".to_owned());
                break;
            }
            // Nothing is playing; stay open and let real audio arrive later.
            heard = true;
            signal(&mut ready, Ok(()));
        }

        if is_tap {
            let gap = last_emit.elapsed();
            if gap >= GAP_AFTER {
                let n = (gap.as_millis() / FRAME_DUR.as_millis()).max(1) as u32;
                for _ in 0..n {
                    shared.push(zero_frame(speaker));
                }
                last_emit += FRAME_DUR * n;
            }
        }

        if last_alive.elapsed() >= ALIVE_CHECK {
            last_alive = Instant::now();
            if !source.is_alive() {
                outcome = Err("device lost".to_owned());
                break;
            }
        }
    }

    // Stop IO (and destroy tap / aggregate device) before the IO proc's context goes away.
    drop(source);
    drop(ctx);
    outcome
}
