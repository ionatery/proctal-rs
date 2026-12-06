//! macOS platform (14+): Core Audio process tap (system audio) and Core Audio input device
//! (microphone) through `cidre`, Keychain secrets, TCC permission probes, ScreenCaptureKit
//! screenshots (which leave out Proctal's own windows). The overlay's screen-share privacy
//! (NSWindow sharingType) lives in the Tauri shell, not here.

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
