//! `prefs.json`: `AppPreferences` with `#[serde(default)]` migration.

use std::path::{Path, PathBuf};

use super::{quarantine, storage_err, write_atomic};
use crate::{AppPreferences, Result, PREFS_SCHEMA_VERSION};

pub struct PrefsStore {
    path: PathBuf,
}

impl PrefsStore {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self { path: dir.as_ref().join("prefs.json") }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads preferences. A missing file gives defaults; a corrupt file is moved aside
    /// (`prefs.json.corrupt-*`) and defaults are returned. Fields added by newer app
    /// versions are filled from defaults, and the schema version is brought up to date.
    pub fn load(&self) -> Result<AppPreferences> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(AppPreferences::default()),
            Err(e) => return Err(storage_err("read preferences", e)),
        };
        match serde_json::from_str::<AppPreferences>(&text) {
            Ok(p) => Ok(Self::normalise(p)),
            Err(_) => {
                quarantine(&self.path);
                Ok(AppPreferences::default())
            }
        }
    }

    pub fn save(&self, prefs: &AppPreferences) -> Result<()> {
        let json = serde_json::to_vec_pretty(&Self::normalise(prefs.clone()))
            .map_err(|e| storage_err("encode preferences", e))?;
        write_atomic(&self.path, &json)
    }

    fn normalise(mut p: AppPreferences) -> AppPreferences {
        p.answer_font_px = p.answer_font_px.clamp(13, 24);
        p.schema_version = PREFS_SCHEMA_VERSION;
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ResponseStructure;

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(PrefsStore::new(dir.path()).load().unwrap(), AppPreferences::default());
    }

    #[test]
    fn round_trips_and_leaves_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let s = PrefsStore::new(dir.path().join("nested"));
        let p = AppPreferences {
            response_structure: ResponseStructure::Star,
            custom_instructions: "Use Rust.".into(),
            save_history: true,
            ..AppPreferences::default()
        };
        s.save(&p).unwrap();
        s.save(&p).unwrap(); // overwrite goes through rename
        assert_eq!(s.load().unwrap(), p);
        let names: Vec<_> = std::fs::read_dir(dir.path().join("nested")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names.len(), 1, "{names:?}");
    }

    // Ported: ResponseStructureAndInstructionsPersistWithoutChangingOldDefaults.
    #[test]
    fn old_files_migrate_with_defaults_for_new_fields() {
        let dir = tempfile::tempdir().unwrap();
        let s = PrefsStore::new(dir.path());
        std::fs::write(s.path(), r#"{"schema_version":0,"answer_model":"m","answer_font_px":99,"unknown_future":1}"#).unwrap();
        let p = s.load().unwrap();
        assert_eq!(p.answer_model, "m");
        assert_eq!(p.answer_font_px, 24);
        assert_eq!(p.schema_version, PREFS_SCHEMA_VERSION);
        assert_eq!(p.response_structure, ResponseStructure::Structured);
        assert!(p.mic_enabled && !p.save_history);
    }

    #[test]
    fn corrupt_file_is_quarantined_not_lost() {
        let dir = tempfile::tempdir().unwrap();
        let s = PrefsStore::new(dir.path());
        std::fs::write(s.path(), "{ nope").unwrap();
        assert_eq!(s.load().unwrap(), AppPreferences::default());
        assert!(!s.path().exists());
        let backups = std::fs::read_dir(dir.path()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains("corrupt")).count();
        assert_eq!(backups, 1);
    }

    #[cfg(unix)]
    #[test]
    fn file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let s = PrefsStore::new(dir.path());
        s.save(&AppPreferences::default()).unwrap();
        assert_eq!(std::fs::metadata(s.path()).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
