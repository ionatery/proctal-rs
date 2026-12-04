//! Global shortcuts. M0.5 registers only show/hide; the other four arrive with the engine.

use proctal_core::HotkeyMap;
use tauri::{AppHandle, Wry};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::windows;

pub fn plugin() -> tauri::plugin::TauriPlugin<Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                windows::toggle_overlay(app);
            }
        })
        .build()
}

/// (Re)registers shortcuts from preferences. Failures (taken by another app, bad string)
/// are logged, never fatal.
pub fn apply(app: &AppHandle, map: &HotkeyMap) {
    let gs = app.global_shortcut();
    if let Err(e) = gs.unregister_all() {
        tracing::warn!(error = %e, "unregister_all failed");
    }
    if let Some(acc) = map.show_hide.as_deref().filter(|s| !s.trim().is_empty()) {
        match gs.register(acc) {
            Ok(()) => tracing::info!(accelerator = acc, "registered show/hide hotkey"),
            Err(e) => tracing::warn!(accelerator = acc, error = %e, "show/hide hotkey not registered"),
        }
    }
    // TODO(M2): listen, answer, capture, practice.
}
