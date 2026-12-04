//! Permissions and appearance, read from the registry.

use std::os::windows::process::CommandExt;
use std::process::Command;

use proctal_core::contracts::{Appearance, Permission, PermissionStatus, Permissions};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

pub struct WinSystem;

const CONSENT: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";

fn consent_value(root: &windows_registry::Key, sub: &str) -> Option<String> {
    let path = if sub.is_empty() { CONSENT.to_owned() } else { format!(r"{CONSENT}\{sub}") };
    root.open(path).ok()?.get_string("Value").ok()
}

fn mic_status() -> PermissionStatus {
    // "Deny" at any level (machine, user, desktop apps) wins; "Allow" means granted.
    let vals = [
        consent_value(LOCAL_MACHINE, ""),
        consent_value(CURRENT_USER, ""),
        consent_value(CURRENT_USER, "NonPackaged"),
    ];
    if vals.iter().flatten().any(|v| v.eq_ignore_ascii_case("Deny")) {
        PermissionStatus::Denied
    } else if vals.iter().flatten().any(|v| v.eq_ignore_ascii_case("Allow")) {
        PermissionStatus::Granted
    } else {
        PermissionStatus::Unknown
    }
}

impl Permissions for WinSystem {
    fn status(&self, p: Permission) -> PermissionStatus {
        match p {
            Permission::Microphone => mic_status(),
            Permission::SystemAudio | Permission::ScreenRecording => PermissionStatus::Granted,
        }
    }

    fn request(&self, p: Permission) {
        if p != Permission::Microphone {
            return;
        }
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Err(e) = Command::new("cmd")
            .args(["/C", "start", "", "ms-settings:privacy-microphone"])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            tracing::warn!("could not open microphone privacy settings: {e}");
        }
    }
}

impl Appearance for WinSystem {
    fn reduce_transparency(&self) -> bool {
        CURRENT_USER
            .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|k| k.get_u32("EnableTransparency"))
            .map(|v| v == 0)
            .unwrap_or(false)
    }
}
