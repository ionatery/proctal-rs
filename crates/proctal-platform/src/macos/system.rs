//! Permission probes/requests and appearance.

use cidre::{av, blocks};
use proctal_core::contracts::{Appearance, Permission, PermissionStatus, Permissions};

use super::ffi;

pub struct MacSystem;

pub fn mic_status() -> PermissionStatus {
    match av::CaptureDevice::authorization_status_for_media_type(av::MediaType::audio()) {
        Ok(av::AuthorizationStatus::Authorized) => PermissionStatus::Granted,
        Ok(av::AuthorizationStatus::NotDetermined) => PermissionStatus::NotDetermined,
        Ok(av::AuthorizationStatus::Denied | av::AuthorizationStatus::Restricted) => {
            PermissionStatus::Denied
        }
        Err(_) => PermissionStatus::Unknown,
    }
}

/// Shows the system microphone prompt (only effective while status is `NotDetermined`).
pub fn request_mic() {
    // The handler is invoked later on an arbitrary queue; we do not need the answer because
    // callers re-read `mic_status`.
    let mut block = blocks::SendBlock::new1(|_granted: bool| {});
    if av::CaptureDevice::request_access_for_media_type_ch(av::MediaType::audio(), &mut block)
        .is_err()
    {
        tracing::warn!("microphone permission request threw an Objective-C exception");
    }
}

impl Permissions for MacSystem {
    fn status(&self, p: Permission) -> PermissionStatus {
        match p {
            Permission::Microphone => mic_status(),
            Permission::ScreenRecording => {
                if ffi::screen_access_granted() {
                    PermissionStatus::Granted
                } else {
                    // The API cannot tell "never asked" from "denied".
                    PermissionStatus::NotDetermined
                }
            }
            // No preflight API for the process tap: known only after the first capture.
            Permission::SystemAudio => PermissionStatus::Unknown,
        }
    }

    fn request(&self, p: Permission) {
        match p {
            Permission::Microphone => match mic_status() {
                PermissionStatus::NotDetermined => request_mic(),
                PermissionStatus::Granted => {}
                _ => ffi::open_privacy_pane("Privacy_Microphone"),
            },
            Permission::ScreenRecording => {
                if !ffi::screen_access_granted() && !ffi::request_screen_access() {
                    // The prompt only appears once; afterwards the user must use Settings.
                    ffi::open_privacy_pane("Privacy_ScreenCapture");
                }
            }
            // VERIFY: Privacy_AudioCapture is the "System Audio Recording Only" pane (14.4+);
            // on 14.0-14.3 macOS falls back to the Privacy & Security root.
            Permission::SystemAudio => ffi::open_privacy_pane("Privacy_AudioCapture"),
        }
    }
}

impl Appearance for MacSystem {
    fn reduce_transparency(&self) -> bool {
        ffi::reduce_transparency()
    }
}
