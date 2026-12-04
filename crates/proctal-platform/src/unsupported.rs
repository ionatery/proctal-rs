//! Fallback platform: every call returns `Unsupported`. Lets core and CI build on Linux.

use std::sync::Arc;

use async_trait::async_trait;
use futures::stream::BoxStream;
use proctal_core::contracts::*;

use crate::Platform;

pub struct Unsupported;

fn err(what: &str) -> ProctalError {
    ProctalError::Unsupported(what.to_owned())
}

#[async_trait]
impl AudioSourceFactory for Unsupported {
    fn list_devices(&self, _speaker: Speaker) -> Result<Vec<AudioDevice>> {
        Ok(Vec::new())
    }
    async fn open(
        &self,
        _s: Speaker,
        _d: Option<String>,
    ) -> Result<BoxStream<'static, AudioFrame>> {
        Err(err("audio capture"))
    }
}

impl SecretStore for Unsupported {
    fn get(&self, _account: &str) -> Result<Option<String>> {
        Err(err("secret storage"))
    }
    fn set(&self, _account: &str, _value: Option<&str>) -> Result<()> {
        Err(err("secret storage"))
    }
}

#[async_trait]
impl ScreenCapture for Unsupported {
    async fn capture_display_under_pointer(&self) -> Result<Attachment> {
        Err(err("screen capture"))
    }
}

impl Permissions for Unsupported {
    fn status(&self, _p: Permission) -> PermissionStatus {
        PermissionStatus::Unknown
    }
    fn request(&self, _p: Permission) {}
}

impl Appearance for Unsupported {
    fn reduce_transparency(&self) -> bool {
        false
    }
}

pub fn platform() -> Platform {
    let u = Arc::new(Unsupported);
    Platform {
        audio: u.clone(),
        secrets: u.clone(),
        capture: u.clone(),
        permissions: u.clone(),
        appearance: u,
    }
}
