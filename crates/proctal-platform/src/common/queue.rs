//! Bounded drop-oldest frame queue exposed as a `Stream`, and the helper that runs a blocking
//! capture thread behind it. Used by the Windows (WASAPI) and macOS (Core Audio) back ends.
//!
//! Lifetime rules (one owner each):
//! - the consumer's `FrameStream` sets `stop` when dropped, and it exists before the thread is
//!   spawned, so cancelling or failing `open` also stops the thread;
//! - the thread's `FinishGuard` sets `done` however the thread ends (error or panic), so a
//!   stream never stays pending forever.

use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use futures::stream::BoxStream;
use futures::task::AtomicWaker;
use futures::Stream;
use proctal_core::contracts::{AudioFrame, ProctalError, Result, FRAME_MS};

/// Duration of one frame.
pub(crate) const FRAME_DUR: Duration = Duration::from_millis(FRAME_MS as u64);
/// Frames buffered between the capture thread and the consumer (5 s).
const QUEUE_CAP: usize = 50;
/// How long a driver may take to initialise before `open` gives up.
const INIT_TIMEOUT: Duration = Duration::from_secs(10);

/// Reports whether the capture thread's setup succeeded.
pub(crate) type Ready = futures::channel::oneshot::Sender<Result<()>>;

pub(crate) struct Shared {
    queue: Mutex<VecDeque<AudioFrame>>,
    waker: AtomicWaker,
    /// Producer finished (device lost, stopped or panicked).
    done: AtomicBool,
    /// Consumer dropped; producer must exit.
    stop: AtomicBool,
    warned: AtomicBool,
}

impl Shared {
    fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::with_capacity(QUEUE_CAP)),
            waker: AtomicWaker::new(),
            done: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            warned: AtomicBool::new(false),
        }
    }

    /// Producer side: queue a frame, dropping the oldest if the consumer is too slow.
    pub(crate) fn push(&self, f: AudioFrame) {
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

    /// Producer side: true once the consumer is gone and the thread should exit.
    pub(crate) fn should_stop(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn finish(&self) {
        self.done.store(true, Ordering::Release);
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

struct FinishGuard(Arc<Shared>);

impl Drop for FinishGuard {
    fn drop(&mut self) {
        self.0.finish();
    }
}

fn dev_err(e: impl std::fmt::Display) -> ProctalError {
    ProctalError::Device(e.to_string())
}

/// Runs `body` on a dedicated thread called `name` and returns the stream it feeds. `body`
/// must send exactly one message on `Ready` once the device is initialised (or failed), then
/// push frames until `Shared::should_stop`.
pub(crate) async fn open_stream<F>(name: String, body: F) -> Result<BoxStream<'static, AudioFrame>>
where
    F: FnOnce(&Shared, Ready) -> std::result::Result<(), String> + Send + 'static,
{
    open_stream_with(INIT_TIMEOUT, name, body).await
}

pub(crate) async fn open_stream_with<F>(
    init_timeout: Duration,
    name: String,
    body: F,
) -> Result<BoxStream<'static, AudioFrame>>
where
    F: FnOnce(&Shared, Ready) -> std::result::Result<(), String> + Send + 'static,
{
    let shared = Arc::new(Shared::new());
    // Created before the thread: dropping this future (a cancelled open), a timeout or a setup
    // error drops it and sets `stop`, so the thread cannot outlive an `open` that gave up.
    let stream = FrameStream(shared.clone());
    let (ready_tx, ready_rx) = futures::channel::oneshot::channel::<Result<()>>();
    let thread_shared = shared.clone();
    let thread_name = name.clone();
    std::thread::Builder::new()
        .name(name)
        .spawn(move || {
            let guard = FinishGuard(thread_shared);
            if let Err(e) = body(&guard.0, ready_tx) {
                tracing::error!("audio capture ({thread_name}) ended: {e}");
            }
        })
        .map_err(dev_err)?;
    match tokio::time::timeout(init_timeout, ready_rx).await {
        Ok(Ok(Ok(()))) => Ok(Box::pin(stream)),
        Ok(Ok(Err(e))) => Err(e),
        Ok(Err(_)) => Err(ProctalError::Device(
            "capture thread exited during start".into(),
        )),
        Err(_) => Err(ProctalError::Device(
            "the audio device did not respond in time".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use proctal_core::contracts::Speaker;

    fn frame_with_rms(rms: f32) -> AudioFrame {
        AudioFrame {
            speaker: Speaker::Candidate,
            pcm16: bytes::Bytes::from_static(&[0; 4]),
            rms,
        }
    }

    async fn wait_for(flag: &AtomicBool) -> bool {
        for _ in 0..200 {
            if flag.load(Ordering::SeqCst) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    }

    /// Blocks until the consumer side is gone, then records that the thread saw it.
    fn stop_flagger(
        flag: Arc<AtomicBool>,
    ) -> impl FnOnce(&Shared, Ready) -> std::result::Result<(), String> + Send {
        move |shared, _ready| {
            while !shared.should_stop() {
                std::thread::sleep(Duration::from_millis(5));
            }
            flag.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    #[tokio::test]
    async fn frames_flow_and_dropping_the_stream_stops_the_thread() {
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let mut s = open_stream("t-flow".into(), move |shared, ready| {
            let _ = ready.send(Ok(()));
            shared.push(frame_with_rms(0.5));
            while !shared.should_stop() {
                std::thread::sleep(Duration::from_millis(5));
            }
            flag.store(true, Ordering::SeqCst);
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(s.next().await.unwrap().rms, 0.5);
        drop(s);
        assert!(wait_for(&stopped).await, "thread must see the stop request");
    }

    /// F3: cancelling `open` (the future is dropped) must still stop the capture thread.
    #[tokio::test]
    async fn cancelled_open_stops_the_thread() {
        let stopped = Arc::new(AtomicBool::new(false));
        // Setup never reports ready, so only the drop of the open future can end the thread.
        let open = open_stream("t-cancel".into(), stop_flagger(stopped.clone()));
        assert!(tokio::time::timeout(Duration::from_millis(50), open)
            .await
            .is_err());
        assert!(
            wait_for(&stopped).await,
            "dropping the open future must set stop"
        );
    }

    /// A driver that hangs during init cannot stall `open`.
    #[tokio::test]
    async fn hung_init_times_out_and_stops_the_thread() {
        let stopped = Arc::new(AtomicBool::new(false));
        let r = open_stream_with(
            Duration::from_millis(60),
            "t-hung".into(),
            stop_flagger(stopped.clone()),
        )
        .await;
        assert!(matches!(r, Err(ProctalError::Device(m)) if m.contains("did not respond")));
        assert!(wait_for(&stopped).await);
    }

    #[tokio::test]
    async fn setup_error_is_returned_and_a_panicking_thread_cannot_hang_open() {
        let r = open_stream("t-err".into(), |_s, ready| {
            let _ = ready.send(Err(ProctalError::Device("no such device".into())));
            Err("no such device".into())
        })
        .await;
        assert!(matches!(r, Err(ProctalError::Device(m)) if m == "no such device"));

        let r = open_stream(
            "t-panic".into(),
            |_s, _ready| -> std::result::Result<(), String> { panic!("driver bug") },
        )
        .await;
        assert!(matches!(r, Err(ProctalError::Device(m)) if m.contains("exited during start")));
    }

    #[tokio::test]
    async fn a_thread_that_dies_after_start_ends_the_stream_after_draining() {
        let mut s = open_stream(
            "t-die".into(),
            |shared, ready| -> std::result::Result<(), String> {
                let _ = ready.send(Ok(()));
                shared.push(frame_with_rms(0.1));
                panic!("device vanished");
            },
        )
        .await
        .unwrap();
        assert!(s.next().await.is_some(), "queued frame is still delivered");
        assert!(
            s.next().await.is_none(),
            "then the stream ends instead of pending forever"
        );
    }

    #[tokio::test]
    async fn slow_consumer_loses_the_oldest_frames() {
        let mut s = open_stream("t-slow".into(), |shared, ready| {
            for i in 0..(QUEUE_CAP + 10) {
                shared.push(frame_with_rms(i as f32 / 1000.0));
            }
            let _ = ready.send(Ok(()));
            Ok(())
        })
        .await
        .unwrap();
        let mut got = Vec::new();
        while let Some(f) = s.next().await {
            got.push(f.rms);
        }
        assert_eq!(got.len(), QUEUE_CAP);
        assert!(
            (got[0] - 10.0 / 1000.0).abs() < 1e-6,
            "oldest 10 dropped, got first {}",
            got[0]
        );
    }
}
