//! FROZEN (PLAN §4). Owner: Opus. Per-OS implementations of the platform traits
//! declared in `proctal_core::contracts`. A2 owns `macos/**`, A3 owns `windows/**`.
//! Each OS module must expose `pub fn platform() -> Platform`.

use std::sync::Arc;

pub use proctal_core::contracts::{
    Appearance, AudioSourceFactory, Permission, PermissionStatus, Permissions, ProctalError,
    ScreenCapture, SecretStore,
};

/// Keychain / Credential Manager service name for every secret.
pub const SECRET_SERVICE: &str = "com.proctal.app";

#[derive(Clone)]
pub struct Platform {
    pub audio: Arc<dyn AudioSourceFactory>,
    pub secrets: Arc<dyn SecretStore>,
    pub capture: Arc<dyn ScreenCapture>,
    pub permissions: Arc<dyn Permissions>,
    pub appearance: Arc<dyn Appearance>,
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod common;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::platform;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::platform;

/// Stub implementations returning `Unsupported`; also the starting point for OS modules.
#[allow(dead_code)]
mod unsupported;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub use unsupported::platform;
