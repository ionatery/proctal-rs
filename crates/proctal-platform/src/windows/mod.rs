//! Windows platform: WASAPI loopback + mic, Credential Manager, registry-based
//! permission/appearance probes, xcap screen capture. No content protection of any kind.

use std::sync::Arc;

use crate::Platform;

mod audio;
mod capture;
mod resample;
mod secrets;
mod system;

pub fn platform() -> Platform {
    let sys = Arc::new(system::WinSystem);
    Platform {
        audio: Arc::new(audio::WinAudio),
        secrets: Arc::new(secrets::WinSecrets),
        capture: Arc::new(capture::WinCapture),
        permissions: sys.clone(),
        appearance: sys,
    }
}
