//! Tauri commands: one-line forwards to the engine and core stores. No business logic.

use std::sync::Arc;

use proctal_core::providers::{API_KEY_ACCOUNT, TRANSCRIBE_KEY_ACCOUNT};
use proctal_core::{
    AppPreferences, AudioDevice, ContextDocument, DocKind, EngineEvent, HistoryEntry, Levels,
    Permission, PermissionStatus, ProctalError, SessionPhase, Speaker, UserAction,
};
use tauri::ipc::{Channel, InvokeBody, Request};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::state::{sanitize_prefs, AppState};
use crate::{hotkeys, security, shell};

type S<'a> = State<'a, Arc<AppState>>;
type Res<T> = Result<T, String>;

const MAX_DOC_BYTES: usize = 10 * 1024 * 1024;
/// Pasted or dropped images: same cap as the engine's own input limit.
const MAX_IMAGE_BYTES: usize = 25 * 1024 * 1024;

fn msg(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
pub fn perform(state: S<'_>, action: UserAction) {
    state.perform(action);
}

#[tauri::command]
pub fn subscribe_events(state: S<'_>, on_event: Channel<EngineEvent>) {
    state.hub.subscribe_events(on_event);
}

#[tauri::command]
pub fn subscribe_phase(state: S<'_>, on_event: Channel<SessionPhase>) {
    state.hub.subscribe_phase(on_event);
}

#[tauri::command]
pub fn subscribe_levels(state: S<'_>, on_event: Channel<Levels>) {
    state.hub.subscribe_levels(on_event);
}

#[tauri::command]
pub fn get_prefs(state: S<'_>) -> AppPreferences {
    state.prefs_snapshot()
}

/// Re-registers hotkeys first: a conflicting shortcut rejects the save and keeps the old ones.
/// Runs off the main thread (hotkey registration plus an fsync) and one save at a time.
#[tauri::command(async)]
pub fn set_prefs(app: AppHandle, state: S<'_>, prefs: AppPreferences) -> Res<()> {
    let _gate = state.prefs_gate.lock().unwrap_or_else(|p| p.into_inner());
    let prefs = sanitize_prefs(prefs).map_err(msg)?;
    let old = state.prefs_snapshot().hotkeys;
    if prefs.hotkeys != old {
        if let Err(e) = hotkeys::apply(&app, &prefs.hotkeys) {
            if let Err(e2) = hotkeys::apply(&app, &old) {
                tracing::warn!(error = %e2, "couldn't restore previous hotkeys");
            }
            return Err(e);
        }
    }
    state.save_prefs(prefs).map_err(msg)?;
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
    let prefs = sanitize_prefs(prefs).map_err(msg)?;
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
            proctal_core::providers::ws::check_realtime(&conn).await.map_err(msg)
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
#[tauri::command(async)]
pub fn secret_set(state: S<'_>, account: String, value: Option<String>) -> Res<()> {
    check_account(&account)?;
    let value = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    state.platform.secrets.set(&account, value.as_deref()).map_err(msg)
}

#[tauri::command(async)]
pub fn secret_has(state: S<'_>, account: String) -> Res<bool> {
    check_account(&account)?;
    Ok(state.platform.secrets.get(&account).map_err(msg)?.is_some_and(|v| !v.is_empty()))
}

/// Captures the display under the pointer and hands the JPEG to the engine
/// (`AddImage`); the thumbnail comes back as `EngineEvent::Images`.
pub async fn capture_into_engine(state: &AppState) -> Result<(), ProctalError> {
    let att = state.platform.capture.capture_display_under_pointer().await?;
    state.perform(UserAction::AddImage(att.jpeg));
    Ok(())
}

#[tauri::command]
pub async fn capture_screen(state: S<'_>) -> Res<()> {
    capture_into_engine(&state).await.map_err(msg)
}

/// Raw request body = image bytes (PNG, JPEG or WebP), from a paste or a drop. The engine
/// decodes, downsizes and answers with `EngineEvent::Images`.
#[tauri::command]
pub fn add_image(state: S<'_>, request: Request<'_>) -> Res<()> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("Couldn't add the image: no image data was sent.".into());
    };
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("That image is larger than 25 MB. Use a smaller one.".into());
    }
    if !is_supported_image(bytes) {
        return Err("Use a PNG, JPEG or WebP image.".into());
    }
    state.perform(UserAction::AddImage(bytes.clone().into()));
    Ok(())
}

/// Magic-number check: PNG, JPEG, or WebP (`RIFF....WEBP`).
fn is_supported_image(b: &[u8]) -> bool {
    b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
        || b.starts_with(&[0xFF, 0xD8, 0xFF])
        || (b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP")
}

#[tauri::command]
pub fn set_editor_focus(app: AppHandle, focused: bool) {
    shell::set_editor_focus(&app, focused);
}

#[tauri::command]
pub fn hide_overlay(app: AppHandle) {
    shell::hide_overlay(&app);
}

#[tauri::command]
pub fn show_main_window(app: AppHandle) {
    shell::show_main(&app);
}

// ---- Audio ----

#[tauri::command(async)]
pub fn list_devices(state: S<'_>, speaker: Speaker) -> Res<Vec<AudioDevice>> {
    state.platform.audio.list_devices(speaker).map_err(msg)
}

// ---- Context documents ----

#[tauri::command]
pub fn list_documents(state: S<'_>) -> Res<Vec<ContextDocument>> {
    state.list_documents().map_err(msg)
}

/// Resume / CV -> Resume; job / JD / description -> JobDescription; anything else Notes.
fn guess_kind(name: &str) -> DocKind {
    let n = name.to_lowercase();
    if n.contains("resume") || n.contains("résumé") || n.contains("cv") {
        DocKind::Resume
    } else if n.contains("job") || n.contains("jd") || n.contains("description") {
        DocKind::JobDescription
    } else {
        DocKind::Notes
    }
}

/// Raw request body = file bytes; the percent-encoded name travels in `x-doc-name`.
#[tauri::command]
pub async fn import_document(state: S<'_>, request: Request<'_>) -> Res<ContextDocument> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("Couldn't import the document: no file data was sent.".into());
    };
    if bytes.len() > MAX_DOC_BYTES {
        return Err("That file is larger than 10 MB. Choose a smaller file or paste the text instead.".into());
    }
    let raw = request.headers().get("x-doc-name").and_then(|v| v.to_str().ok()).unwrap_or("document");
    let name = percent_encoding::percent_decode_str(raw).decode_utf8_lossy().into_owned();
    let kind = guess_kind(&name);
    let bytes = bytes.clone();
    let doc = tauri::async_runtime::spawn_blocking(move || proctal_core::import::import_bytes(&name, &bytes, kind))
        .await
        .map_err(msg)?
        .map_err(msg)?;
    let saved = doc.clone();
    state.with_documents(|store| Ok((store.upsert(saved)?, ()))).map_err(msg)?;
    Ok(doc)
}

/// The UI sends `id: ""` to create; Rust then assigns the id and import time.
#[derive(serde::Deserialize)]
pub struct DocInput {
    id: String,
    title: String,
    kind: DocKind,
    text: String,
    #[serde(default)]
    imported_at: i64,
}

#[tauri::command(async)]
pub fn save_document(state: S<'_>, doc: DocInput) -> Res<ContextDocument> {
    let (id, imported_at) = if doc.id.trim().is_empty() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
        (Uuid::new_v4(), now)
    } else {
        (Uuid::parse_str(doc.id.trim()).map_err(msg)?, doc.imported_at)
    };
    let out = ContextDocument { id, title: doc.title, kind: doc.kind, text: doc.text, imported_at };
    let saved = out.clone();
    state.with_documents(|store| Ok((store.upsert(saved)?, ()))).map_err(msg)?;
    Ok(out)
}

#[tauri::command(async)]
pub fn delete_document(state: S<'_>, id: String) -> Res<()> {
    let id = Uuid::parse_str(&id).map_err(msg)?;
    state.with_documents(|store| Ok((store.remove(id)?, ()))).map_err(msg)
}

// ---- History ----

fn matches(e: &HistoryEntry, q: &str) -> bool {
    let has = |s: &str| s.to_lowercase().contains(q);
    has(&e.question)
        || has(&e.answer)
        || e.feedback.as_ref().is_some_and(|f| {
            has(&f.model_answer)
                || f.worked.iter().chain(&f.improve).any(|s| has(s))
                || f.scores.iter().any(|s| has(&s.criterion) || has(&s.note))
        })
}

#[tauri::command(async)]
pub fn list_history(state: S<'_>, query: Option<String>) -> Res<Vec<HistoryEntry>> {
    let all = state.history.list(0, usize::MAX).map_err(msg)?;
    match query.map(|q| q.trim().to_lowercase()).filter(|q| !q.is_empty()) {
        Some(q) => Ok(all.into_iter().filter(|e| matches(e, &q)).collect()),
        None => Ok(all),
    }
}

#[tauri::command(async)]
pub fn delete_history(state: S<'_>, id: String) -> Res<()> {
    state.history.delete(Uuid::parse_str(&id).map_err(msg)?).map_err(msg)
}

#[tauri::command(async)]
pub fn clear_history(state: S<'_>) -> Res<()> {
    state.history.clear().map_err(msg)
}

// ---- Permissions ----

#[tauri::command(async)]
pub fn permission_status(state: S<'_>, permission: Permission) -> PermissionStatus {
    state.platform.permissions.status(permission)
}

#[tauri::command(async)]
pub fn request_permission(state: S<'_>, permission: Permission) -> PermissionStatus {
    state.platform.permissions.request(permission);
    state.platform.permissions.status(permission)
}
