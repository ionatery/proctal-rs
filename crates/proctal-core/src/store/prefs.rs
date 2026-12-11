//! `prefs.json`: `AppPreferences` with `#[serde(default)]` migration.

use std::path::{Path, PathBuf};

use super::{quarantine, storage_err, write_atomic};
use crate::{AppPreferences, HotkeyMap, ProctalError, Result, PREFS_SCHEMA_VERSION};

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

/// The `schema_version` recorded in the file; files that predate versioning count as 0.
fn schema_version_of(text: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|v| v.get("schema_version")?.as_u64())
        .unwrap_or(0)
}

/// Hotkey ids in `HotkeyMap` field order.
const HOTKEY_IDS: [&str; 9] = [
    "show_hide",
    "listen",
    "answer",
    "capture",
    "practice",
    "adjust_overlay",
    "navigate_overlay",
    "focus_overlay",
    "answer_images",
];

/// Shortcuts added after the first release. A file written before one existed gets its serde
/// default, which is left unbound if the user already uses that key elsewhere.
const LATER_HOTKEY_IDS: [&str; 3] = ["navigate_overlay", "focus_overlay", "answer_images"];

fn hotkey_ref<'a>(h: &'a HotkeyMap, id: &str) -> &'a Option<String> {
    match id {
        "show_hide" => &h.show_hide,
        "listen" => &h.listen,
        "answer" => &h.answer,
        "capture" => &h.capture,
        "practice" => &h.practice,
        "adjust_overlay" => &h.adjust_overlay,
        "navigate_overlay" => &h.navigate_overlay,
        "focus_overlay" => &h.focus_overlay,
        _ => &h.answer_images,
    }
}

fn hotkey_mut<'a>(h: &'a mut HotkeyMap, id: &str) -> &'a mut Option<String> {
    match id {
        "show_hide" => &mut h.show_hide,
        "listen" => &mut h.listen,
        "answer" => &mut h.answer,
        "capture" => &mut h.capture,
        "practice" => &mut h.practice,
        "adjust_overlay" => &mut h.adjust_overlay,
        "navigate_overlay" => &mut h.navigate_overlay,
        "focus_overlay" => &mut h.focus_overlay,
        _ => &mut h.answer_images,
    }
}

/// The schema 1 default for a shortcut. `None` when there was none (`navigate_overlay`,
/// `focus_overlay`, `answer_images`), or when
/// the schema 1 default was unbound (`practice`, which is matched by "unbound" instead).
fn previous_default(id: &str) -> Option<&'static str> {
    match id {
        "show_hide" => Some("CmdOrCtrl+Shift+Space"),
        "listen" => Some("CmdOrCtrl+Shift+F8"),
        "answer" => Some("CmdOrCtrl+Shift+Enter"),
        "capture" => Some("CmdOrCtrl+Shift+S"),
        "adjust_overlay" => Some("CmdOrCtrl+Shift+M"),
        _ => None,
    }
}

/// Moves shortcuts still on their schema 1 defaults to the schema 2 defaults (bare F-keys).
/// Customised values are kept. A migrated shortcut that would now share an accelerator with
/// another one goes back to its old value, so a migration never creates a duplicate.
fn migrate_hotkeys_from_v1(h: &mut HotkeyMap) {
    let new = HotkeyMap::default();
    let mut migrated: Vec<(&'static str, Option<String>)> = Vec::new();
    for id in HOTKEY_IDS {
        let current = hotkey_ref(h, id);
        let was_default = match id {
            // Unbound in schema 1 on both platforms; the new default binds it on macOS only.
            "practice" => current.is_none(),
            "navigate_overlay" | "focus_overlay" | "answer_images" => false,
            // Schema 1 on macOS shipped F11 for capture, which macOS reserves for Show Desktop.
            "capture" if cfg!(target_os = "macos") && current.as_deref() == Some("F11") => true,
            _ => current.as_deref() == previous_default(id),
        };
        let target = hotkey_ref(&new, id).clone();
        if was_default && *current != target {
            let old = std::mem::replace(hotkey_mut(h, id), target);
            migrated.push((id, old));
        }
    }
    for (id, old) in migrated {
        let Some(value) = hotkey_ref(h, id).clone() else {
            continue;
        };
        let clash = HOTKEY_IDS.iter().any(|other| {
            *other != id
                && hotkey_ref(h, other)
                    .as_deref()
                    .is_some_and(|v| v.eq_ignore_ascii_case(&value))
        });
        if clash {
            *hotkey_mut(h, id) = old;
        }
    }
}

/// Unbinds a later-added shortcut that the file did not mention when its default is already
/// used by another shortcut, so an upgrade never creates a duplicate.
fn unbind_new_shortcuts_that_clash(h: &mut HotkeyMap, text: &str) {
    let saved = serde_json::from_str::<serde_json::Value>(text).ok();
    let in_file = |id: &str| {
        saved
            .as_ref()
            .and_then(|v| v.get("hotkeys")?.get(id))
            .is_some()
    };
    for id in LATER_HOTKEY_IDS {
        if in_file(id) {
            continue;
        }
        let Some(value) = hotkey_ref(h, id).clone() else {
            continue;
        };
        let clash = HOTKEY_IDS.iter().any(|other| {
            *other != id
                && hotkey_ref(h, other)
                    .as_deref()
                    .is_some_and(|v| v.eq_ignore_ascii_case(&value))
        });
        if clash {
            *hotkey_mut(h, id) = None;
        }
    }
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
            Ok(mut p) => {
                if schema_version_of(&text) < 2 {
                    migrate_hotkeys_from_v1(&mut p.hotkeys);
                }
                unbind_new_shortcuts_that_clash(&mut p.hotkeys, &text);
                Ok(normalise_prefs(p))
            }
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

    fn load_json(json: &str) -> AppPreferences {
        let dir = tempfile::tempdir().unwrap();
        let s = PrefsStore::new(dir.path());
        std::fs::write(s.path(), json).unwrap();
        s.load().unwrap()
    }

    #[test]
    fn schema_one_defaults_migrate_to_function_keys() {
        let p = load_json(
            r#"{"schema_version":1,"hotkeys":{"show_hide":"CmdOrCtrl+Shift+Space","listen":"CmdOrCtrl+Shift+F8","answer":"CmdOrCtrl+Shift+Enter","capture":"CmdOrCtrl+Shift+S","practice":null,"adjust_overlay":"CmdOrCtrl+Shift+M"}}"#,
        );
        assert_eq!(p.hotkeys, HotkeyMap::default());
        assert_eq!(p.hotkeys.navigate_overlay.as_deref(), Some("F6"));
        assert_eq!(p.hotkeys.practice.is_some(), cfg!(target_os = "macos"));
        assert_eq!(p.schema_version, PREFS_SCHEMA_VERSION);
    }

    #[test]
    fn customised_binding_is_kept_during_migration() {
        let p = load_json(
            r#"{"schema_version":1,"hotkeys":{"show_hide":"CmdOrCtrl+Shift+Space","listen":"CmdOrCtrl+Alt+9","answer":"CmdOrCtrl+Shift+Enter","capture":"CmdOrCtrl+Shift+S","practice":null,"adjust_overlay":"CmdOrCtrl+Shift+M"}}"#,
        );
        assert_eq!(p.hotkeys.listen.as_deref(), Some("CmdOrCtrl+Alt+9"));
        assert_eq!(p.hotkeys.show_hide.as_deref(), Some("F8"));
        assert_eq!(p.hotkeys.answer.as_deref(), Some("F10"));
    }

    #[test]
    fn migration_that_would_duplicate_an_accelerator_is_reverted() {
        // show_hide's new default F8 is already taken by a customised answer.
        let p = load_json(
            r#"{"schema_version":1,"hotkeys":{"show_hide":"CmdOrCtrl+Shift+Space","listen":"CmdOrCtrl+Shift+F8","answer":"F8","capture":"CmdOrCtrl+Shift+S","practice":null,"adjust_overlay":"CmdOrCtrl+Shift+M"}}"#,
        );
        assert_eq!(
            p.hotkeys.show_hide.as_deref(),
            Some("CmdOrCtrl+Shift+Space")
        );
        assert_eq!(p.hotkeys.answer.as_deref(), Some("F8"));
        assert_eq!(p.hotkeys.listen.as_deref(), Some("F9"));
        assert_eq!(p.hotkeys.capture, HotkeyMap::default().capture);
    }

    #[test]
    fn macos_schema_one_f11_capture_moves_off_show_desktop() {
        let p = load_json(r#"{"schema_version":1,"hotkeys":{"capture":"F11"}}"#);
        let want = if cfg!(target_os = "macos") {
            "F5"
        } else {
            "F11"
        };
        assert_eq!(p.hotkeys.capture.as_deref(), Some(want));
    }

    #[test]
    fn current_schema_files_are_not_migrated() {
        let p = load_json(
            r#"{"schema_version":2,"hotkeys":{"show_hide":"CmdOrCtrl+Shift+Space","listen":null,"answer":null,"capture":null,"practice":null,"adjust_overlay":null,"navigate_overlay":null}}"#,
        );
        assert_eq!(
            p.hotkeys.show_hide.as_deref(),
            Some("CmdOrCtrl+Shift+Space")
        );
        assert_eq!(p.hotkeys.navigate_overlay, None);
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
    fn v1_file_with_f6_in_use_leaves_navigate_unbound() {
        let dir = tempfile::tempdir().unwrap();
        let s = PrefsStore::new(dir.path());
        std::fs::write(
            s.path(),
            r#"{"schema_version":1,"hotkeys":{"listen":"F6"}}"#,
        )
        .unwrap();
        let p = s.load().unwrap();
        assert_eq!(p.hotkeys.listen.as_deref(), Some("F6"));
        assert_eq!(p.hotkeys.navigate_overlay, None);
    }

    #[test]
    fn schema_two_file_without_focus_shortcut_gets_f4_unless_taken() {
        let p = load_json(r#"{"schema_version":2,"hotkeys":{"listen":"F9"}}"#);
        assert_eq!(p.hotkeys.focus_overlay.as_deref(), Some("F4"));
        let p = load_json(r#"{"schema_version":2,"hotkeys":{"answer":"F4"}}"#);
        assert_eq!(p.hotkeys.answer.as_deref(), Some("F4"));
        assert_eq!(p.hotkeys.focus_overlay, None);
        // Saved explicitly: kept as is.
        let p = load_json(r#"{"schema_version":2,"hotkeys":{"focus_overlay":null}}"#);
        assert_eq!(p.hotkeys.focus_overlay, None);
    }

    #[test]
    fn answer_images_shortcut_defaults_to_f3_unless_taken() {
        let p = load_json(r#"{"schema_version":2,"hotkeys":{"listen":"F9"}}"#);
        assert_eq!(p.hotkeys.answer_images.as_deref(), Some("F3"));
        let p = load_json(r#"{"schema_version":2,"hotkeys":{"capture":"F3"}}"#);
        assert_eq!(p.hotkeys.capture.as_deref(), Some("F3"));
        assert_eq!(p.hotkeys.answer_images, None);
        let p = load_json(r#"{"schema_version":2,"hotkeys":{"answer_images":"F2"}}"#);
        assert_eq!(p.hotkeys.answer_images.as_deref(), Some("F2"));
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
