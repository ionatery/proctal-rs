p = 'crates/proctal-platform/src/windows/audio.rs'
s = open(p, encoding='utf-8').read()

# header + imports
a = s.index('use std::collections::VecDeque;')
b = s.index('fn direction(')
s = s[:a] + '''use std::collections::VecDeque;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::stream::BoxStream;
use proctal_core::contracts::*;
use wasapi::{DeviceEnumerator, Direction, SampleType, StreamMode, WasapiError, WaveFormat};

use crate::common::queue::{open_stream, Ready, Shared, FRAME_DUR};
use crate::common::resample::{zero_frame, Framer};

pub struct WinAudio;

/// Silence longer than this on loopback is filled with zero frames.
const GAP_AFTER: Duration = Duration::from_millis(200);
const WAIT_MS: u32 = 50;

''' + s[b:]

# remove queue section
a = s.index('// ---------------------------------------------------------------------------\n// Bounded drop-oldest queue')
b = s.index('// ---------------------------------------------------------------------------\n// Factory')
s = s[:a] + s[b:]

# open()
a = s.index('    async fn open(')
b = s.index('// ---------------------------------------------------------------------------\n// Capture thread')
s = s[:a] + '''    async fn open(&self, speaker: Speaker, device: Option<String>) -> Result<BoxStream<'static, AudioFrame>> {
        open_stream(format!("proctal-capture-{speaker:?}"), move |shared, ready| {
            let _ = wasapi::initialize_mta();
            capture_thread(speaker, device, shared, ready)
        })
        .await
    }
}

''' + s[b:]

s = s.replace('''    shared: &Shared,
    ready: futures::channel::oneshot::Sender<Result<()>>,
) -> std::result::Result<(), String> {''', '''    shared: &Shared,
    ready: Ready,
) -> std::result::Result<(), String> {''')
s = s.replace('while !shared.stop.load(Ordering::Acquire) {', 'while !shared.should_stop() {')
open(p, 'w', encoding='utf-8').write(s)

p = 'crates/proctal-platform/src/windows/mod.rs'
s = open(p, encoding='utf-8').read()
s = s.replace('mod resample;\n', '')
open(p, 'w', encoding='utf-8').write(s)

p = 'crates/proctal-platform/src/lib.rs'
s = open(p, encoding='utf-8').read()
s = s.replace('#[cfg(target_os = "macos")]\nmod macos;', '#[cfg(any(target_os = "macos", target_os = "windows"))]\nmod common;\n\n#[cfg(target_os = "macos")]\nmod macos;', 1)
open(p, 'w', encoding='utf-8').write(s)

# macOS: mechanical
p = 'crates/proctal-platform/src/macos/mod.rs'
s = open(p, encoding='utf-8').read()
s = s.replace('mod resample;\n', '')
open(p, 'w', encoding='utf-8').write(s)

p = 'crates/proctal-platform/src/macos/audio.rs'
s = open(p, encoding='utf-8').read()
a = s.index('use std::collections::VecDeque;')
b = s.index('use proctal_core::contracts::*;')
s = s[:a] + '''use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::stream::BoxStream;
''' + s[b:]
s = s.replace('use super::resample::{zero_frame, Framer};\n', 'use crate::common::queue::{open_stream, Ready, Shared, FRAME_DUR};\nuse crate::common::resample::{zero_frame, Framer};\n')
s = s.replace('''/// Frames buffered between the capture thread and the consumer (5 s).
const QUEUE_CAP: usize = 50;
const FRAME_DUR: Duration = Duration::from_millis(FRAME_MS as u64);
''', '')
a = s.index('// ---------------------------------------------------------------------------\n// Bounded drop-oldest queue')
b = s.index('// ---------------------------------------------------------------------------\n// Factory')
s = s[:a] + s[b:]
a = s.index('        let shared = Arc::new(Shared {')
b = s.index('// ---------------------------------------------------------------------------\n// Capture thread')
s = s[:a] + '''        open_stream(format!("proctal-capture-{speaker:?}"), move |shared, ready| {
            capture_thread(speaker, device, shared, ready)
        })
        .await
    }
}

''' + s[b:]
s = s.replace('type Ready = futures::channel::oneshot::Sender<Result<()>>;\n\n', '')
s = s.replace('while !shared.stop.load(Ordering::Acquire) {', 'while !shared.should_stop() { // VERIFY: Shared/open_stream moved to crate::common (not compiled on this machine)')
open(p, 'w', encoding='utf-8').write(s)
print('ok')
