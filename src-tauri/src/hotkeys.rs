//! Global shortcuts from `prefs.hotkeys`, each forwarded to the engine or window code.

use std::sync::Arc;

use proctal_core::{HotkeyMap, UserAction};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::state::AppState;
use crate::{adjust, nav, shell};

#[derive(Clone, Copy)]
enum Hotkey {
    ShowHide,
    Listen,
    Answer,
    Capture,
    Practice,
    AdjustOverlay,
    NavigateOverlay,
    FocusOverlay,
    AnswerImages,
}

impl Hotkey {
    fn label(self) -> &'static str {
        match self {
            Hotkey::ShowHide => "show/hide",
            Hotkey::Listen => "listen",
            Hotkey::Answer => "answer",
            Hotkey::Capture => "capture",
            Hotkey::Practice => "practice",
            Hotkey::AdjustOverlay => "adjust overlay",
            Hotkey::NavigateOverlay => "navigate overlay",
            Hotkey::FocusOverlay => "overlay focus mode",
            Hotkey::AnswerImages => "answer from images",
        }
    }

    fn run(self, app: &AppHandle) {
        match self {
            Hotkey::ShowHide => return shell::toggle_overlay(app),
            Hotkey::AdjustOverlay => return adjust::toggle(app),
            Hotkey::NavigateOverlay => return nav::toggle(app),
            Hotkey::FocusOverlay => return shell::toggle_focus_mode(app),
            _ => {}
        }
        let state = app.state::<Arc<AppState>>().inner().clone();
        match self {
            Hotkey::ShowHide
            | Hotkey::AdjustOverlay
            | Hotkey::NavigateOverlay
            | Hotkey::FocusOverlay => {}
            Hotkey::AnswerImages => state.perform(UserAction::AnswerImages),
            Hotkey::Listen => state.perform(UserAction::ToggleListening),
            Hotkey::Answer => state.perform(UserAction::Answer { typed: None }),
            Hotkey::Practice => state.perform(UserAction::StartPractice {
                count: None,
                mix: None,
            }),
            Hotkey::Capture => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = crate::commands::capture_into_engine(&app, &state).await {
                        tracing::warn!(error = %e, "hotkey capture failed");
                    }
                });
            }
        }
    }
}

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new().build()
}

/// Replaces all registered shortcuts with `map`. Every shortcut is attempted; failures are
/// named in the returned error (the caller restores the previous map when saving).
pub fn apply(app: &AppHandle, map: &HotkeyMap) -> Result<(), String> {
    // unregister_all below would drop the adjust keys without telling the overlay.
    adjust::exit(app);
    nav::exit(app);
    let gs = app.global_shortcut();
    if let Err(e) = gs.unregister_all() {
        tracing::warn!(error = %e, "unregister_all failed");
    }
    let entries = [
        (Hotkey::ShowHide, &map.show_hide),
        (Hotkey::Listen, &map.listen),
        (Hotkey::Answer, &map.answer),
        (Hotkey::Capture, &map.capture),
        (Hotkey::Practice, &map.practice),
        (Hotkey::AdjustOverlay, &map.adjust_overlay),
        (Hotkey::NavigateOverlay, &map.navigate_overlay),
        (Hotkey::FocusOverlay, &map.focus_overlay),
        (Hotkey::AnswerImages, &map.answer_images),
    ];
    let mut failed = Vec::new();
    for (key, acc) in entries {
        let Some(acc) = acc.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let result = gs.on_shortcut(acc, move |app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                key.run(app);
            }
        });
        match result {
            Ok(()) => tracing::info!(accelerator = acc, action = key.label(), "registered hotkey"),
            Err(e) => {
                tracing::warn!(accelerator = acc, action = key.label(), error = %e, "hotkey not registered");
                failed.push(format!("{acc} ({})", key.label()));
            }
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Couldn't register {}: another app may already use that shortcut. Choose a different one.",
            failed.join(", ")
        ))
    }
}
