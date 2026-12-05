//! Preferences, documents and history (JSON Lines) stores (A1b).
//!
//! All files live in one data directory (the Tauri `app_data_dir`), are written
//! atomically (temp file in the same directory, then rename) and are created owner-only
//! (`0600`) on Unix. Windows relies on the per-user profile ACL.

mod documents;
mod history;
mod prefs;

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;

use crate::ProctalError;

pub use documents::DocumentsStore;
pub use history::HistoryStore;
pub use prefs::{
    normalise_prefs, sanitize_prefs, PrefsStore, CAPTION_PX_MAX, CAPTION_PX_MIN, FONT_PX_MAX,
    FONT_PX_MIN, UI_SCALE_MAX, UI_SCALE_MIN,
};

pub(crate) fn storage_err(context: &str, e: impl std::fmt::Display) -> ProctalError {
    ProctalError::Storage(format!("{context}: {e}"))
}

/// Opens options for a new private file.
pub(crate) fn private_options() -> OpenOptions {
    #[allow(unused_mut)]
    let mut o = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o
}

/// Atomically replaces `path` with `bytes`.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ProctalError> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(|e| storage_err("create data folder", e))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple()));
    let result = (|| -> std::io::Result<()> {
        let mut f: File = private_options().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(storage_err(&format!("write {name}"), e));
    }
    Ok(())
}

/// Moves an unreadable file aside so the app can start fresh without losing it.
pub(crate) fn quarantine(path: &Path) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let backup = path.with_file_name(format!("{name}.corrupt-{}", unique_stamp()));
    let _ = fs::rename(path, backup);
}

fn unique_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}-{}", &uuid::Uuid::new_v4().simple().to_string()[..6])
}

/// Wall-clock milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
