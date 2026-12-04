//! Tauri commands: one-line forwards. No business logic.

use std::sync::Arc;

use base64::Engine as _;
use proctal_core::providers::{API_KEY_ACCOUNT, TRANSCRIBE_KEY_ACCOUNT};
use proctal_core::{AppPreferences, AttachmentThumb, EngineEvent, Levels, SessionPhase, UserAction};
use tauri::ipc::Channel;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::broadcast::error::RecvError;

use crate::state::AppState;
use crate::{hotkeys, security, windows};

type S<'a> = State<'a, Arc<AppState>>;
type Res<T> = Result<T, String>;

fn msg(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
pub fn perform(state: S<'_>, action: UserAction) {
    state.shim.perform(action);
}

#[tauri::command]
pub fn subscribe_events(state: S<'_>, on_event: Channel<EngineEvent>) {
    tracing::debug!("subscribe_events");
    let mut rx = state.shim.events();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(e) => {
                    if on_event.send(e).is_err() {
                        break; // webview gone or reloaded
                    }
                }
                Err(RecvError::Lagged(n)) => tracing::warn!(dropped = n, "event subscriber lagged"),
                Err(RecvError::Closed) => break,
            }
        }
    });
}

#[tauri::command]
pub fn subscribe_phase(state: S<'_>, on_event: Channel<SessionPhase>) {
    tracing::debug!("subscribe_phase");
    let mut rx = state.shim.phase();
    tauri::async_runtime::spawn(async move {
        loop {
            let v = *rx.borrow_and_update();
            if on_event.send(v).is_err() || rx.changed().await.is_err() {
                break;
            }
        }
    });
}

#[tauri::command]
pub fn subscribe_levels(state: S<'_>, on_event: Channel<Levels>) {
    tracing::debug!("subscribe_levels");
    let mut rx = state.shim.levels();
    tauri::async_runtime::spawn(async move {
        // The producer publishes at <= 20 Hz; `changed` coalesces anything faster.
        while rx.changed().await.is_ok() {
            let v = *rx.borrow_and_update();
            if on_event.send(v).is_err() {
                break;
            }
        }
    });
}

#[tauri::command]
pub fn get_prefs(state: S<'_>) -> AppPreferences {
    tracing::debug!("get_prefs");
    state.prefs_snapshot()
}

#[tauri::command]
pub fn set_prefs(app: AppHandle, state: S<'_>, prefs: AppPreferences) -> Res<()> {
    let saved = state.update_prefs(prefs).map_err(msg)?;
    hotkeys::apply(&app, &saved.hotkeys);
    Ok(())
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TestTarget {
    Answer,
    Transcription,
}

/// Tests the given (unsaved) settings with the saved key. Returns milliseconds: time to
/// first token (answer) or to the first realtime session event (transcription).
#[tauri::command]
pub async fn test_connection(state: S<'_>, prefs: AppPreferences, target: TestTarget) -> Res<u64> {
    let prefs = crate::prefs::sanitize(prefs).map_err(msg)?;
    match target {
        TestTarget::Answer => {
            proctal_core::providers::check_connection(state.factory.as_ref(), &prefs).await.map_err(msg)
        }
        TestTarget::Transcription => {
            let conn = proctal_core::providers::transcription_connection(
                state.platform.secrets.as_ref(),
                &prefs,
            )
            .map_err(msg)?;
            proctal_core::providers::realtime_check::check_realtime(&conn).await.map_err(msg)
        }
    }
}

/// Re-validates (https / mailto only), then asks before opening in the default app.
#[tauri::command]
pub fn open_link(app: AppHandle, url: String) -> Res<()> {
    let url = security::validate_link(&url).ok_or_else(|| "That link type isn't allowed.".to_string())?;
    let target = url.to_string();
    let shown: String = target.chars().take(200).collect();
    let app2 = app.clone();
    app.dialog()
        .message(format!("Open this link in your browser?\n\n{shown}"))
        .title("Open link")
        .buttons(MessageDialogButtons::OkCancelCustom("Open".into(), "Cancel".into()))
        .show(move |yes| {
            if yes {
                if let Err(e) = app2.opener().open_url(&target, None::<&str>) {
                    tracing::warn!(error = %e, "open_url failed");
                }
            }
        });
    Ok(())
}

fn check_account(account: &str) -> Res<()> {
    if account == API_KEY_ACCOUNT || account == TRANSCRIBE_KEY_ACCOUNT {
        Ok(())
    } else {
        Err("Unknown secret.".into())
    }
}

/// `value: None` (or blank) deletes. Keys are write-only from the UI's point of view.
#[tauri::command]
pub async fn secret_set(state: S<'_>, account: String, value: Option<String>) -> Res<()> {
    check_account(&account)?;
    let value = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    state.platform.secrets.set(&account, value.as_deref()).map_err(msg)
}

#[tauri::command]
pub async fn secret_has(state: S<'_>, account: String) -> Res<bool> {
    check_account(&account)?;
    tracing::debug!("secret_has");
    Ok(state.platform.secrets.get(&account).map_err(msg)?.is_some_and(|v| !v.is_empty()))
}

#[tauri::command]
pub async fn capture_screen(state: S<'_>) -> Res<()> {
    let att = state.platform.capture.capture_display_under_pointer().await.map_err(msg)?;
    let thumb = tauri::async_runtime::spawn_blocking(move || thumbnail(&att)).await.map_err(msg)??;
    state.shim.emit(EngineEvent::Images(vec![thumb]));
    Ok(())
}

fn thumbnail(att: &proctal_core::Attachment) -> Res<AttachmentThumb> {
    let img = image::load_from_memory(&att.jpeg).map_err(msg)?.thumbnail(160, 160);
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).map_err(msg)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&out);
    Ok(AttachmentThumb {
        id: att.id,
        data_url: format!("data:image/jpeg;base64,{b64}"),
        width: att.width,
        height: att.height,
    })
}

#[tauri::command]
pub fn set_editor_focus(app: AppHandle, focused: bool) {
    windows::set_editor_focus(&app, focused);
}

#[tauri::command]
pub fn hide_overlay(app: AppHandle) {
    windows::hide_overlay(&app);
}

#[tauri::command]
pub fn show_main_window(app: AppHandle) {
    windows::show_main(&app);
}
