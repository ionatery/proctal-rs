//! Core Audio capture sources: a global process tap (system audio, excluding our own process)
//! and a plain input device (microphone). Both deliver mono f32 chunks through the same IO
//! proc into an mpsc channel; `audio.rs` frames and resamples them.
//!
//! All Core Audio / cidre objects here are `!Send`: create, use and drop them on the capture
//! thread only.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;

use cidre::core_audio::hardware::StartedDevice;
use cidre::core_audio::hardware_tapping::AudioHardwareDestroyProcessTap;
use cidre::core_audio::{aggregate_device_keys as agg_keys, sub_device_keys as sub_keys};
use cidre::{cat, cf, core_audio as ca, ns, os};
use proctal_core::contracts::{ProctalError, Result};

use super::ffi;

const TAP_NAME: &str = "proctal-process-tap";
const AGG_NAME: &str = "proctal-tap-aggregate";

/// Number of live tap sessions in this process; orphan cleanup only runs when zero.
static ACTIVE_TAPS: AtomicUsize = AtomicUsize::new(0);

fn dev_err(e: impl std::fmt::Debug) -> ProctalError {
    ProctalError::Device(format!("{e:?}"))
}

// ---------------------------------------------------------------------------
// IO proc
// ---------------------------------------------------------------------------

/// Client data handed to the IO proc. Boxed by the owner so its address is stable.
pub struct Ctx {
    pub tx: Sender<Vec<f32>>,
}

const MAX_BUFFERS: usize = 32;

extern "C" fn io_proc(
    _device: ca::Device,
    _now: &cat::AudioTimeStamp,
    input: &cat::AudioBufList<1>,
    _input_time: &cat::AudioTimeStamp,
    _output: &mut cat::AudioBufList<1>,
    _output_time: &cat::AudioTimeStamp,
    ctx: Option<&mut Ctx>,
) -> os::Status {
    let Some(ctx) = ctx else {
        return os::Status::default();
    };
    let n = (input.number_buffers as usize).min(MAX_BUFFERS);
    if n == 0 {
        return os::Status::default();
    }
    // SAFETY: `AudioBufferList` is a header followed by `number_buffers` `AudioBuffer`s in one
    // allocation owned by Core Audio and valid for the whole callback. cidre's `BufList<1>`
    // only declares the first element, so we walk the remaining ones with pointer arithmetic
    // from the address of the `buffers` field. Each buffer holds `data_bytes_size` bytes of
    // Float32 samples (checked at setup); reads are unaligned-safe.
    let mono = unsafe {
        let first = std::ptr::addr_of!(input.buffers) as *const cat::AudioBuf;
        let mut frames = usize::MAX;
        let mut total_channels = 0usize;
        for i in 0..n {
            let b = first.add(i).read();
            let ch = (b.number_channels as usize).max(1);
            frames = frames.min(b.data_bytes_size as usize / 4 / ch);
            total_channels += ch;
        }
        if frames == 0 || frames == usize::MAX {
            return os::Status::default();
        }
        let mut mono = vec![0.0f32; frames];
        for i in 0..n {
            let b = first.add(i).read();
            if b.data.is_null() {
                continue;
            }
            let ch = (b.number_channels as usize).max(1);
            let samples = b.data as *const f32;
            for (f, out) in mono.iter_mut().enumerate() {
                for c in 0..ch {
                    *out += samples.add(f * ch + c).read_unaligned();
                }
            }
        }
        let inv = 1.0 / total_channels as f32;
        for s in &mut mono {
            *s *= inv;
        }
        mono
    };
    // A full/closed channel just drops audio; never block the realtime thread.
    let _ = ctx.tx.send(mono);
    os::Status::default()
}

// ---------------------------------------------------------------------------
// Running source
// ---------------------------------------------------------------------------

/// What the capture thread needs from a running source, plus RAII teardown on drop.
pub trait Source {
    fn sample_rate(&self) -> u32;
    fn is_alive(&self) -> bool;
}

struct Running<D: AsRef<ca::Device>> {
    started: Option<StartedDevice<D>>,
    proc_id: ca::DeviceIoProcId,
    rate: u32,
    tap: Option<ca::TapGuard>,
}

impl<D: AsRef<ca::Device>> Source for Running<D> {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn is_alive(&self) -> bool {
        self.started.as_ref().is_some_and(|s| {
            let d: &ca::Device = (**s).as_ref();
            d.is_alive().unwrap_or(true)
        })
    }
}

impl<D: AsRef<ca::Device>> Drop for Running<D> {
    fn drop(&mut self) {
        if let Some(s) = self.started.take() {
            match s.stop() {
                Ok(dev) => {
                    let r: &ca::Device = dev.as_ref();
                    let d: ca::Device = *r;
                    ffi::destroy_io_proc(d, self.proc_id);
                    drop(dev); // destroys the aggregate device (no-op for a plain input device)
                }
                Err(e) => tracing::warn!("AudioDeviceStop failed: {e:?}"),
            }
        }
        // The tap guard (if any) is destroyed after the aggregate device that used it.
        self.tap = None;
    }
}

/// Wrapper so the ACTIVE_TAPS counter is released exactly once, after the tap is destroyed.
struct TapSession(Option<Running<ca::AggregateDevice>>);

impl Source for TapSession {
    fn sample_rate(&self) -> u32 {
        self.0.as_ref().map_or(0, |r| r.sample_rate())
    }
    fn is_alive(&self) -> bool {
        self.0.as_ref().is_some_and(|r| r.is_alive())
    }
}

impl Drop for TapSession {
    fn drop(&mut self) {
        self.0 = None;
        ACTIVE_TAPS.fetch_sub(1, Ordering::AcqRel);
    }
}

fn require_f32(asbd: &cat::AudioStreamBasicDesc, what: &str) -> Result<()> {
    let float = asbd.format_flags.contains(cat::AudioFormatFlags::IS_FLOAT);
    if float && asbd.bits_per_channel == 32 {
        Ok(())
    } else {
        Err(ProctalError::Device(format!(
            "{what} uses an unsupported sample format ({} bit, float={float})",
            asbd.bits_per_channel
        )))
    }
}

// ---------------------------------------------------------------------------
// System audio: process tap
// ---------------------------------------------------------------------------

/// Destroys taps and aggregate devices left behind by a previous run (crash / kill -9).
/// Skipped while any tap of this process is alive.
pub fn cleanup_orphans() {
    if ACTIVE_TAPS.load(Ordering::Acquire) != 0 {
        return;
    }
    match ca::System::taps() {
        Ok(taps) => {
            for t in taps {
                let ours = t
                    .desc()
                    .ok()
                    .and_then(|d| d.name())
                    .is_some_and(|n| n.to_string() == TAP_NAME);
                if ours {
                    // SAFETY: `t` is a tap id just listed by the HAL; destroying a stale id only
                    // returns an error status.
                    let status = unsafe { AudioHardwareDestroyProcessTap(*t) };
                    tracing::info!("destroyed orphaned process tap: {status:?}");
                }
            }
        }
        Err(e) => tracing::debug!("could not list taps: {e:?}"),
    }
    match ca::System::devices() {
        Ok(devs) => {
            for d in devs {
                if d.name().is_ok_and(|n| n.to_string() == AGG_NAME) {
                    ffi::destroy_aggregate_device(d.0 .0);
                    tracing::info!("destroyed orphaned aggregate device");
                }
            }
        }
        Err(e) => tracing::debug!("could not list devices: {e:?}"),
    }
}

/// Global tap of every process except ours, as a private aggregate device on the default
/// output device, read by an IO proc.
pub fn start_system_tap(ctx: &mut Ctx) -> Result<Box<dyn Source>> {
    cleanup_orphans();

    // Exclude our own audio object (if we have one; we normally play nothing).
    let own = ca::Process::with_pid(std::process::id() as i32).ok();
    let own_num = own.as_ref().map(|p| ns::Number::with_u32(p.0 .0));
    let excluded: cidre::arc::R<ns::Array<ns::Number>> = match own_num.as_ref() {
        Some(n) => ns::Array::from_slice(&[&**n]),
        None => ns::Array::new(),
    };

    let mut desc = ca::TapDesc::with_mono_global_tap_excluding_processes(&excluded);
    let name = ns::String::with_str(TAP_NAME);
    desc.set_name(Some(&*name));
    desc.set_private(true);
    let tap = desc.create_process_tap().map_err(|e| {
        ProctalError::Device(format!(
            "could not create the system audio tap ({e:?}). macOS 14.2 or later is required"
        ))
    })?;
    ACTIVE_TAPS.fetch_add(1, Ordering::AcqRel);
    // From here on `guard` owns the counter increment, whatever path we exit through.
    struct CounterGuard(bool);
    impl Drop for CounterGuard {
        fn drop(&mut self) {
            if self.0 {
                ACTIVE_TAPS.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }
    let mut guard = CounterGuard(true);

    let asbd = tap.asbd().map_err(dev_err)?;
    require_f32(&asbd, "the system audio tap")?;

    let output = ca::System::default_output_device().map_err(dev_err)?;
    let output_uid = output.uid().map_err(dev_err)?;
    let sub_device =
        cf::DictionaryOf::with_keys_values(&[sub_keys::uid()], &[output_uid.as_type_ref()]);
    let sub_tap = cf::DictionaryOf::with_keys_values(
        &[sub_keys::uid()],
        &[tap.uid().map_err(dev_err)?.as_type_ref()],
    );

    let dict = cf::DictionaryOf::with_keys_values(
        &[
            agg_keys::is_private(),
            agg_keys::is_stacked(),
            agg_keys::tap_auto_start(),
            agg_keys::name(),
            agg_keys::main_sub_device(),
            agg_keys::uid(),
            agg_keys::sub_device_list(),
            agg_keys::tap_list(),
        ],
        &[
            cf::Boolean::value_true().as_type_ref(),
            cf::Boolean::value_false(),
            cf::Boolean::value_true(),
            cf::str!(c"proctal-tap-aggregate"),
            &output_uid,
            &cf::Uuid::new().to_cf_string(),
            &cf::ArrayOf::from_slice(&[sub_device.as_ref()]),
            &cf::ArrayOf::from_slice(&[sub_tap.as_ref()]),
        ],
    );
    let agg = ca::AggregateDevice::with_desc(&dict).map_err(dev_err)?;
    // The IO proc delivers the aggregate device's rate, which follows the output device.
    let rate = agg
        .nominal_sample_rate()
        .ok()
        .filter(|r| *r > 0.0)
        .unwrap_or(asbd.sample_rate)
        .round() as u32;

    let proc_id = agg.create_io_proc_id(io_proc, Some(ctx)).map_err(dev_err)?;
    let started = ca::device_start(agg, Some(proc_id)).map_err(dev_err)?;

    guard.0 = false; // ownership of the counter moves into TapSession
    Ok(Box::new(TapSession(Some(Running {
        started: Some(started),
        proc_id,
        rate,
        tap: Some(tap),
    }))))
}

/// True when some other process currently has audio output running. Used to tell "nothing is
/// playing" from "the tap is blind" when the tap only yields zeros.
pub fn other_process_is_playing() -> bool {
    let me = std::process::id() as i32;
    let Ok(procs) = ca::System::processes() else {
        return true;
    };
    procs
        .iter()
        .any(|p| p.pid().map_or(true, |pid| pid != me) && p.is_running_output().unwrap_or(false))
}

// ---------------------------------------------------------------------------
// Microphone: input device
// ---------------------------------------------------------------------------

fn input_channels(d: &ca::Device) -> usize {
    d.input_stream_cfg()
        .map(|cfg| {
            cfg.buffers()
                .iter()
                .map(|b| b.number_channels as usize)
                .sum()
        })
        .unwrap_or(0)
}

pub fn list_input_devices() -> Result<Vec<proctal_core::contracts::AudioDevice>> {
    let default_uid = ca::System::default_input_device()
        .ok()
        .and_then(|d| d.uid().ok())
        .map(|u| u.to_string());
    let mut out = Vec::new();
    for d in ca::System::devices().map_err(dev_err)? {
        if input_channels(&d) == 0 {
            continue;
        }
        let Ok(uid) = d.uid() else { continue };
        let id = uid.to_string();
        if id == AGG_NAME || d.name().is_ok_and(|n| n.to_string() == AGG_NAME) {
            continue;
        }
        let name = d
            .name()
            .map(|n| n.to_string())
            .unwrap_or_else(|_| id.clone());
        let is_default = default_uid.as_deref() == Some(id.as_str());
        out.push(proctal_core::contracts::AudioDevice {
            id,
            name,
            is_default,
        });
    }
    Ok(out)
}

pub fn start_mic(device: Option<&str>, ctx: &mut Ctx) -> Result<Box<dyn Source>> {
    let dev = match device {
        Some(uid) => {
            let d = ca::Device::with_uid(&cf::String::from_str(uid))
                .map_err(|e| ProctalError::Device(format!("device not found: {e:?}")))?;
            if d.is_unknown() {
                return Err(ProctalError::Device("device not found".into()));
            }
            d
        }
        None => ca::System::default_input_device().map_err(dev_err)?,
    };
    if input_channels(&dev) == 0 {
        return Err(ProctalError::Device(
            "device is not valid for this audio source".into(),
        ));
    }
    let asbd = dev.input_asbd().map_err(dev_err)?;
    require_f32(&asbd, "the microphone")?;
    let rate = dev
        .actual_sample_rate()
        .ok()
        .filter(|r| *r > 0.0)
        .unwrap_or(asbd.sample_rate)
        .round() as u32;

    let proc_id = dev.create_io_proc_id(io_proc, Some(ctx)).map_err(dev_err)?;
    // On failure the proc id is destroyed by the caller dropping nothing: do it here.
    let started = match ca::device_start(dev, Some(proc_id)) {
        Ok(s) => s,
        Err(e) => {
            ffi::destroy_io_proc(dev, proc_id);
            return Err(dev_err(e));
        }
    };
    Ok(Box::new(Running {
        started: Some(started),
        proc_id,
        rate,
        tap: None,
    }))
}
