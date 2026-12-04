//! TEMPORARY preference store (A1 owns stores later): JSON in `app_data_dir`, written
//! atomically (temp file + rename).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use proctal_core::{AppPreferences, ProctalError, PREFS_SCHEMA_VERSION};

pub fn load(path: &Path) -> AppPreferences {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "prefs file unreadable; using defaults");
            AppPreferences::default()
        }),
        Err(_) => AppPreferences::default(),
    }
}

/// Validates and normalises prefs coming from the UI.
pub fn sanitize(mut p: AppPreferences) -> Result<AppPreferences, ProctalError> {
    p.schema_version = PREFS_SCHEMA_VERSION;
    p.answer_font_px = p.answer_font_px.clamp(13, 24);
    let ep = p.endpoint.trim();
    if !ep.is_empty() {
        proctal_core::endpoint::validate_endpoint(ep)
            .map_err(|e| ProctalError::InvalidEndpoint(e.to_string()))?;
    }
    p.endpoint = ep.to_owned();
    let tep = p.transcribe_endpoint.trim();
    if !tep.is_empty() {
        proctal_core::endpoint::validate_endpoint(tep)
            .map_err(|e| ProctalError::InvalidEndpoint(e.to_string()))?;
    }
    p.transcribe_endpoint = tep.to_owned();
    Ok(p)
}

pub fn save(path: &PathBuf, p: &AppPreferences) -> Result<(), ProctalError> {
    let io = |e: std::io::Error| ProctalError::Storage(e.to_string());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(io)?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_vec_pretty(p).map_err(|e| ProctalError::Storage(e.to_string()))?;
    {
        let mut f = fs::File::create(&tmp).map_err(io)?;
        f.write_all(&json).map_err(io)?;
        f.sync_all().map_err(io)?;
    }
    fs::rename(&tmp, path).map_err(io)
}
