//! macOS platform (14+): Core Audio process tap (system audio) and Core Audio input device
//! (microphone) through `cidre`, Keychain secrets, TCC permission probes, ScreenCaptureKit
//! screenshots. No content protection, sharing-type or capture-exclusion calls of any kind.

use std::sync::Arc;

use crate::Platform;

mod audio;
mod capture;
mod ffi;
mod secrets;
mod system;
mod tap;

pub fn platform() -> Platform {
    let sys = Arc::new(system::MacSystem);
    Platform {
        audio: Arc::new(audio::MacAudio),
        secrets: Arc::new(secrets::MacSecrets),
        capture: Arc::new(capture::MacCapture),
        permissions: sys.clone(),
        appearance: sys,
    }
}
