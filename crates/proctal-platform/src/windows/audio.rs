//! WASAPI capture: loopback on a render endpoint (Interviewer) or a capture endpoint (Candidate).
//! Both go through the same shared-mode event-driven loop on a dedicated thread.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::stream::BoxStream;
use futures::task::AtomicWaker;
use futures::Stream;
use proctal_core::contracts::*;
use wasapi::{DeviceEnumerator, Direction, SampleType, StreamMode, WasapiError, WaveFormat};

use super::resample::{zero_frame, Framer};

pub struct WinAudio;

/// Frames buffered between the capture thread and the consumer (5 s).
const QUEUE_CAP: usize = 50;
const FRAME_DUR: Duration = Duration::from_millis(FRAME_MS as u64);
/// Silence longer than this on loopback is filled with zero frames.
const GAP_AFTER: Duration = Duration::from_millis(200);
const WAIT_MS: u32 = 50;

fn direction(speaker: Speaker) -> Direction {
    match speaker {
        Speaker::Interviewer => Direction::Render,
        Speaker::Candidate => Direction::Capture,
    }
}

fn dev_err(e: impl std::fmt::Display) -> ProctalError {
    ProctalError::Device(e.to_string())
}

// ---------------------------------------------------------------------------
// Bounded drop-oldest queue exposed as a Stream
// ---------------------------------------------------------------------------

struct Shared {
    queue: Mutex<VecDeque<AudioFrame>>,
    waker: AtomicWaker,
    /// Producer finished (device lost or stopped).
    done: AtomicBool,
    /// Consumer dropped; producer must exit.
    stop: AtomicBool,
    warned: AtomicBool,
}

impl Shared {
    fn push(&self, f: AudioFrame) {
        if let Ok(mut q) = self.queue.lock() {
            if q.len() >= QUEUE_CAP {
                q.pop_front();
                if !self.warned.swap(true, Ordering::Relaxed) {
                    tracing::warn!("audio consumer is too slow; dropping oldest frames");
                }
            }
            q.push_back(f);
        }
        self.waker.wake();
    }
}

struct FrameStream(Arc<Shared>);

impl Stream for FrameStream {
    type Item = AudioFrame;
    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<AudioFrame>> {
        let s = &self.0;
        s.waker.register(cx.waker());
        if let Ok(mut q) = s.queue.lock() {
            if let Some(f) = q.pop_front() {
                return Poll::Ready(Some(f));
            }
        }
        if s.done.load(Ordering::Acquire) {
            // Drain anything pushed between the pop and the flag read.
            if let Ok(mut q) = s.queue.lock() {
                return Poll::Ready(q.pop_front());
            }
            return Poll::Ready(None);
        }
        Poll::Pending
    }
}

impl Drop for FrameStream {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
    }
}

// ---------------------------------------------------------------------------
// Factory
// ---------------------------------------------------------------------------

fn list_blocking(speaker: Speaker) -> Result<Vec<AudioDevice>> {
    let _ = wasapi::initialize_mta();
    let en = DeviceEnumerator::new().map_err(dev_err)?;
    let dir = direction(speaker);
    let default_id = en.get_default_device(dir).and_then(|d| d.get_id()).ok();
    let coll = en.get_device_collection(dir).map_err(dev_err)?;
    let mut out = Vec::new();
    for dev in &coll {
        let dev = dev.map_err(dev_err)?;
        let id = dev.get_id().map_err(dev_err)?;
        let name = dev.get_friendlyname().unwrap_or_else(|_| id.clone());
        let is_default = default_id.as_deref() == Some(id.as_str());
        out.push(AudioDevice { id, name, is_default });
    }
    Ok(out)
}

#[async_trait]
impl AudioSourceFactory for WinAudio {
    fn list_devices(&self, speaker: Speaker) -> Result<Vec<AudioDevice>> {
        // Own thread: COM apartment state of the caller is unknown.
        std::thread::Builder::new()
            .name("proctal-audio-list".into())
            .spawn(move || list_blocking(speaker))
            .map_err(dev_err)?
            .join()
            .map_err(|_| ProctalError::Device("device enumeration panicked".into()))?
    }

    async fn open(&self, speaker: Speaker, device: Option<String>) -> Result<BoxStream<'static, AudioFrame>> {
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::with_capacity(QUEUE_CAP)),
            waker: AtomicWaker::new(),
            done: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            warned: AtomicBool::new(false),
        });
        let (ready_tx, ready_rx) = futures::channel::oneshot::channel::<Result<()>>();
        let th_shared = shared.clone();
        std::thread::Builder::new()
            .name(format!("proctal-capture-{speaker:?}"))
            .spawn(move || {
                let _ = wasapi::initialize_mta();
                let result = capture_thread(speaker, device, &th_shared, ready_tx);
                if let Err(e) = result {
                    tracing::error!("audio capture ({speaker:?}) ended: {e}");
                }
                th_shared.done.store(true, Ordering::Release);
                th_shared.waker.wake();
            })
            .map_err(dev_err)?;
        match ready_rx.await {
            Ok(Ok(())) => Ok(Box::pin(FrameStream(shared))),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(ProctalError::Device("capture thread exited during start".into())),
        }
    }
}

// ---------------------------------------------------------------------------
// Capture thread
// ---------------------------------------------------------------------------

struct Format {
    channels: usize,
    bytes_per_sample: usize,
    float: bool,
    rate: u32,
}

fn parse_format(fmt: &WaveFormat) -> std::result::Result<Format, String> {
    let bits = fmt.get_bitspersample();
    let float = matches!(fmt.get_subformat(), Ok(SampleType::Float));
    let ok = matches!((float, bits), (true, 32) | (false, 16) | (false, 24) | (false, 32));
    if !ok {
        return Err(format!("unsupported sample format ({bits}-bit, float={float})"));
    }
    Ok(Format {
        channels: usize::from(fmt.get_nchannels()).max(1),
        bytes_per_sample: usize::from(bits / 8),
        float,
        rate: fmt.get_samplespersec(),
    })
}

/// Interleaved device bytes -> mono f32 (average of all channels).
fn downmix(bytes: &[u8], f: &Format, out: &mut Vec<f32>) {
    let frame_bytes = f.channels * f.bytes_per_sample;
    for frame in bytes.chunks_exact(frame_bytes) {
        let mut sum = 0.0f32;
        for s in frame.chunks_exact(f.bytes_per_sample) {
            sum += match (f.float, f.bytes_per_sample) {
                (true, _) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                (false, 2) => f32::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0,
                (false, 3) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
                (false, _) => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
            };
        }
        out.push(sum / f.channels as f32);
    }
}

fn capture_thread(
    speaker: Speaker,
    device: Option<String>,
    shared: &Shared,
    ready: futures::channel::oneshot::Sender<Result<()>>,
) -> std::result::Result<(), String> {
    // Setup; any failure is reported to `open` as ProctalError::Device.
    let setup = (|| -> Result<_> {
        let en = DeviceEnumerator::new().map_err(dev_err)?;
        let dir = direction(speaker);
        let dev = match &device {
            Some(id) => en.get_device(id).map_err(|e| ProctalError::Device(format!("device not found: {e}")))?,
            None => en.get_default_device(dir).map_err(dev_err)?,
        };
        if dev.get_direction() != dir {
            return Err(ProctalError::Device("device is not valid for this audio source".into()));
        }
        let mut client = dev.get_iaudioclient().map_err(dev_err)?;
        let wf = client.get_mixformat().map_err(dev_err)?;
        let format = parse_format(&wf).map_err(ProctalError::Device)?;
        let (period, _) = client.get_device_period().map_err(dev_err)?;
        // Render device + Direction::Capture => WASAPI loopback.
        client
            .initialize_client(
                &wf,
                Direction::Capture,
                StreamMode::EventsShared { autoconvert: false, buffer_duration_hns: period },
                None,
            )
            .map_err(dev_err)?;
        let event = client.set_get_eventhandle().map_err(dev_err)?;
        let reader = client.get_audiocaptureclient().map_err(dev_err)?;
        let framer = Framer::new(speaker, format.rate).map_err(ProctalError::Device)?;
        client.start_stream().map_err(dev_err)?;
        Ok((client, event, reader, format, framer))
    })();

    let (client, event, reader, format, mut framer) = match setup {
        Ok(v) => v,
        Err(e) => {
            let msg = e.to_string();
            let _ = ready.send(Err(e));
            return Err(msg);
        }
    };
    let _ = ready.send(Ok(()));

    let pad_gaps = speaker == Speaker::Interviewer;
    let mut raw: VecDeque<u8> = VecDeque::new();
    let mut flat: Vec<u8> = Vec::new();
    let mut mono: Vec<f32> = Vec::new();
    let mut last_emit = Instant::now();
    let mut outcome = Ok(());

    while !shared.stop.load(Ordering::Acquire) {
        match event.wait_for_event(WAIT_MS) {
            Ok(()) | Err(WasapiError::EventTimeout) => {}
            Err(e) => {
                outcome = Err(format!("device wait failed: {e}"));
                break;
            }
        }

        // Drain every pending packet.
        let mut failed = None;
        loop {
            match reader.get_next_packet_size() {
                Ok(Some(0)) | Ok(None) => break,
                Ok(Some(_)) => {}
                Err(e) => {
                    failed = Some(format!("device lost: {e}"));
                    break;
                }
            }
            let before = raw.len();
            match reader.read_from_device_to_deque(&mut raw) {
                Ok(info) => {
                    if info.flags.silent {
                        for b in raw.iter_mut().skip(before) {
                            *b = 0;
                        }
                    }
                }
                Err(e) => {
                    failed = Some(format!("device lost: {e}"));
                    break;
                }
            }
        }
        if let Some(msg) = failed {
            outcome = Err(msg);
            break;
        }

        if !raw.is_empty() {
            flat.clear();
            flat.extend(raw.drain(..));
            let frame_bytes = format.channels * format.bytes_per_sample;
            let usable = flat.len() - flat.len() % frame_bytes;
            // Keep a trailing partial sample frame (should not happen) for the next round.
            raw.extend(&flat[usable..]);
            mono.clear();
            downmix(&flat[..usable], &format, &mut mono);
            let frames = framer.push(&mono);
            if !frames.is_empty() {
                last_emit = Instant::now();
            }
            for f in frames {
                shared.push(f);
            }
        }

        // Loopback is silent when nothing plays: keep time moving with zero frames.
        if pad_gaps {
            let gap = last_emit.elapsed();
            if gap >= GAP_AFTER {
                let n = (gap.as_millis() / FRAME_DUR.as_millis()).max(1) as u32;
                for _ in 0..n {
                    shared.push(zero_frame(speaker));
                }
                last_emit += FRAME_DUR * n;
            }
        }
    }

    let _ = client.stop_stream();
    outcome
}
