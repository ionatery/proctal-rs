//! `prefs.json`: `AppPreferences` with `#[serde(default)]` migration.

use std::path::{Path, PathBuf};

use super::{quarantine, storage_err, write_atomic};
use crate::{AppPreferences, ProctalError, Result, PREFS_SCHEMA_VERSION};

pub const FONT_PX_MIN: u8 = 13;
pub const FONT_PX_MAX: u8 = 24;
pub const CAPTION_PX_MIN: u8 = 11;
pub const CAPTION_PX_MAX: u8 = 18;
pub const UI_SCALE_MIN: u8 = 90;
pub const UI_SCALE_MAX: u8 = 130;

/// Clamps values to their supported range and stamps the current schema version.
pub fn normalise_prefs(mut p: AppPreferences) -> AppPreferences {
    p.answer_font_px = p.answer_font_px.clamp(FONT_PX_MIN, FONT_PX_MAX);
    p.caption_font_px = p.caption_font_px.clamp(CAPTION_PX_MIN, CAPTION_PX_MAX);
    p.ui_scale_pct = p.ui_scale_pct.clamp(UI_SCALE_MIN, UI_SCALE_MAX);
    p.schema_version = PREFS_SCHEMA_VERSION;
    p
}

/// Validates and normalises preferences coming from the UI: trims and checks both endpoints
/// against the allow-list, then [`normalise_prefs`].
pub fn sanitize_prefs(mut p: AppPreferences) -> Result<AppPreferences> {
    for field in [&mut p.endpoint, &mut p.transcribe_endpoint] {
        let trimmed = field.trim().to_owned();
        if !trimmed.is_empty() {
            crate::endpoint::validate_endpoint(&trimmed)
                .map_err(|e| ProctalError::InvalidEndpoint(e.to_string()))?;
        }
        *field = trimmed;
    }
    Ok(normalise_prefs(p))
}

pub struct PrefsStore {
    path: PathBuf,
}

impl PrefsStore {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self {
            path: dir.as_ref().join("prefs.json"),
        }
    }

    #[cfg(test)]
    fn path(&self) -> &Path {
        &self.path
    }

    /// Loads preferences. A missing file gives defaults; a corrupt file is moved aside
    /// (`prefs.json.corrupt-*`) and defaults are returned. Fields added by newer app
    /// versions are filled from defaults, and the schema version is brought up to date.
    pub fn load(&self) -> Result<AppPreferences> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(AppPreferences::default())
            }
            Err(e) => return Err(storage_err("read preferences", e)),
        };
        match serde_json::from_str::<AppPreferences>(&text) {
            Ok(p) => Ok(normalise_prefs(p)),
            Err(_) => {
                quarantine(&self.path);
                Ok(AppPreferences::default())
            }
        }
    }

    pub fn save(&self, prefs: &AppPreferences) -> Result<()> {
        let json = serde_json::to_vec_pretty(&normalise_prefs(prefs.clone()))
            .map_err(|e| storage_err("encode preferences", e))?;
        write_atomic(&self.path, &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ResponseStructure;

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            PrefsStore::new(dir.path()).load().unwrap(),
            AppPreferences::default()
        );
    }

    #[test]
    fn round_trips_and_leaves_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let s = PrefsStore::new(dir.path().join("nested"));
        let p = AppPreferences {
            response_structure: ResponseStructure::Star,
            custom_instructions: "Use Rust.".into(),
            save_history: true,
            screen_share_privacy: true,
            ..AppPreferences::default()
        };
        s.save(&p).unwrap();
        s.save(&p).unwrap(); // overwrite goes through rename
        assert_eq!(s.load().unwrap(), p);
        let names: Vec<_> = std::fs::read_dir(dir.path().join("nested"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
    }

    // Ported: ResponseStructureAndInstructionsPersistWithoutChangingOldDefaults.
    #[test]
    fn old_files_migrate_with_defaults_for_new_fields() {
        let dir = tempfile::tempdir().unwrap();
        let s = PrefsStore::new(dir.path());
        std::fs::write(
            s.path(),
            r#"{"schema_version":0,"answer_model":"m","answer_font_px":99,"unknown_future":1}"#,
        )
        .unwrap();
        let p = s.load().unwrap();
        assert_eq!(p.answer_model, "m");
        assert_eq!(p.answer_font_px, 24);
        assert_eq!(p.schema_version, PREFS_SCHEMA_VERSION);
        assert_eq!(p.response_structure, ResponseStructure::Structured);
        assert!(p.mic_enabled && !p.save_history);
        assert!(!p.screen_share_privacy);
    }

    #[test]
    fn sanitize_trims_validates_and_clamps() {
        let p = AppPreferences {
            endpoint: "  https://a.openai.azure.com  ".into(),
            answer_font_px: 3,
            ..AppPreferences::default()
        };
        let out = sanitize_prefs(p).unwrap();
        assert_eq!(
            (out.endpoint.as_str(), out.answer_font_px),
            ("https://a.openai.azure.com", FONT_PX_MIN)
        );
        let bad = AppPreferences {
            transcribe_endpoint: "https://evil.com".into(),
            ..AppPreferences::default()
        };
        assert!(matches!(
            sanitize_prefs(bad),
            Err(ProctalError::InvalidEndpoint(_))
        ));
        assert!(
            sanitize_prefs(AppPreferences::default()).is_ok(),
            "blank endpoints are allowed"
        );
    }

    #[test]
    fn caption_size_and_scale_are_clamped() {
        let low = AppPreferences {
            caption_font_px: 2,
            ui_scale_pct: 10,
            ..AppPreferences::default()
        };
        let low = sanitize_prefs(low).unwrap();
        assert_eq!((low.caption_font_px, low.ui_scale_pct), (11, 90));
        let high = AppPreferences {
            caption_font_px: 200,
            ui_scale_pct: 250,
            ..AppPreferences::default()
        };
        let high = normalise_prefs(high);
        assert_eq!((high.caption_font_px, high.ui_scale_pct), (18, 130));
        let ok = AppPreferences::default();
        assert_eq!((ok.caption_font_px, ok.ui_scale_pct), (13, 100));
    }

    #[test]
    fn corrupt_file_is_quarantined_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let s = PrefsStore::new(dir.path());
        std::fs::write(s.path(), "{ nope").unwrap();
        assert_eq!(s.load().unwrap(), AppPreferences::default());
        assert!(!s.path().exists());
        let backups = std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains("corrupt")
            })
            .count();
        assert_eq!(backups, 1);
    }

    #[cfg(unix)]
    #[test]
    fn file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let s = PrefsStore::new(dir.path());
        s.save(&AppPreferences::default()).unwrap();
        assert_eq!(
            std::fs::metadata(s.path()).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
