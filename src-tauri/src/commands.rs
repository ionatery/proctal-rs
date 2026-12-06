//! Tauri commands: one-line forwards to the engine and core stores. No business logic.

use std::sync::Arc;

use proctal_core::import::{guess_kind, MAX_DOC_BYTES};
use proctal_core::providers::{API_KEY_ACCOUNT, TRANSCRIBE_KEY_ACCOUNT};
use proctal_core::store::sanitize_prefs;
use proctal_core::{
    AppPreferences, AudioDevice, ContextDocument, DocKind, EngineEvent, HistoryEntry, Levels,
    Permission, PermissionStatus, ProctalError, SessionPhase, Speaker, UserAction,
};
use tauri::ipc::{Channel, InvokeBody, Request};
use tauri::menu::ContextMenu;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::state::AppState;
use crate::{hotkeys, security, shell};

type S<'a> = State<'a, Arc<AppState>>;
type Res<T> = Result<T, String>;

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
    let mut prefs = sanitize_prefs(prefs).map_err(msg)?;
    let current = state.prefs_snapshot();
    // The shell owns these two; a window's copy may be stale (see `set_overlay_opacity`).
    prefs.overlay_bounds = current.overlay_bounds;
    prefs.overlay_opacity = current.overlay_opacity;
    let old = current.hotkeys;
    if prefs.hotkeys != old {
        if let Err(e) = hotkeys::apply(&app, &prefs.hotkeys) {
            if let Err(e2) = hotkeys::apply(&app, &old) {
                tracing::warn!(error = %e2, "couldn't restore previous hotkeys");
            }
            return Err(e);
        }
    }
    let saved = state.save_prefs(prefs).map_err(msg)?;
    shell::apply_screen_share_privacy(&app, saved.screen_share_privacy);
    shell::notify_prefs(&app, &saved);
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
            proctal_core::providers::check_connection(state.factory.as_ref(), &prefs)
                .await
                .map_err(msg)
        }
        TestTarget::Transcription => {
            let conn = proctal_core::providers::transcription_connection(
                state.platform.secrets.as_ref(),
                &prefs,
            )
            .map_err(msg)?;
            proctal_core::providers::ws::check_realtime(&conn)
                .await
                .map_err(msg)
        }
    }
}

/// Copies text (a code block) to the clipboard from Rust: the webview's clipboard refuses
/// writes while the non-activating overlay has no focus.
#[tauri::command]
pub fn copy_text(app: AppHandle, text: String) -> Res<()> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    if text.len() > 1_000_000 {
        return Err("That text is too long to copy.".into());
    }
    app.clipboard().write_text(text).map_err(msg)
}

/// Re-validates (https / mailto only), then asks before opening in the default app.
#[tauri::command]
pub fn open_link(app: AppHandle, url: String) -> Res<()> {
    // The dialog is answered with Enter/Esc/Tab, which navigate and adjust mode hold globally.
    crate::nav::exit(&app);
    crate::adjust::exit(&app);
    let url =
        security::validate_link(&url).ok_or_else(|| "That link type isn't allowed.".to_string())?;
    let target = url.to_string();
    let shown: String = target.chars().take(200).collect();
    let app2 = app.clone();
    app.dialog()
        .message(format!("Open this link in your browser?\n\n{shown}"))
        .title("Open link")
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Open".into(),
            "Cancel".into(),
        ))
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
    state
        .platform
        .secrets
        .set(&account, value.as_deref())
        .map_err(msg)
}

#[tauri::command(async)]
pub fn secret_has(state: S<'_>, account: String) -> Res<bool> {
    check_account(&account)?;
    Ok(state
        .platform
        .secrets
        .get(&account)
        .map_err(msg)?
        .is_some_and(|v| !v.is_empty()))
}

/// Captures the display under the pointer and hands the JPEG to the engine
/// (`AddImage`); the thumbnail comes back as `EngineEvent::Images`.
/// Screenshots the display under the pointer into the engine. Proctal's own windows are left
/// out (the model should see what is underneath): macOS filters them in the capture itself;
/// Windows hides them from capture for the moment of the screenshot.
pub async fn capture_into_engine(app: &AppHandle, state: &AppState) -> Result<(), ProctalError> {
    #[cfg(windows)]
    {
        shell::exclude_own_windows_from_capture(app, true).await;
        // The affinity change takes effect on the next composition.
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    }
    #[cfg(not(windows))]
    let _ = app;
    let att = state.platform.capture.capture_display_under_pointer().await;
    #[cfg(windows)]
    shell::exclude_own_windows_from_capture(app, false).await;
    let att = att?;
    state.hub.images.push_pending(att.jpeg.to_vec());
    state.perform(UserAction::AddImage(att.jpeg));
    Ok(())
}

#[tauri::command]
pub async fn capture_screen(app: AppHandle, state: S<'_>) -> Res<()> {
    capture_into_engine(&app, &state).await.map_err(msg)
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
    state.hub.images.push_pending(bytes.to_vec());
    state.perform(UserAction::AddImage(bytes.clone().into()));
    Ok(())
}

/// The full-size bytes behind an attached image's thumbnail (for the preview and crop).
#[tauri::command]
pub fn get_image_bytes(state: S<'_>, id: String) -> Res<tauri::ipc::Response> {
    let bytes = state
        .hub
        .images
        .get(&id)
        .ok_or_else(|| "The full-size image isn't available.".to_string())?;
    Ok(tauri::ipc::Response::new(bytes.as_ref().clone()))
}

/// Re-attaches the images in `ids` order (remove all, add back the stored originals), so the
/// model sees them in the order the user arranged.
#[tauri::command]
pub fn reorder_images(state: S<'_>, ids: Vec<String>) -> Res<()> {
    let mut stored = Vec::with_capacity(ids.len());
    for id in &ids {
        let bytes = state
            .hub
            .images
            .get(id)
            .ok_or_else(|| "Can't reorder: an image's original isn't available.".to_string())?;
        stored.push((Uuid::parse_str(id).map_err(msg)?, bytes));
    }
    for (id, _) in &stored {
        state.perform(UserAction::RemoveImage { id: *id });
    }
    for (_, bytes) in stored {
        state.hub.images.push_pending(bytes.as_ref().clone());
        state.perform(UserAction::ReAddImage(bytes.as_ref().clone().into()));
    }
    Ok(())
}

/// Live preview (`save: false`) or final value (`save: true`) of the overlay opacity. Saved
/// here rather than through `set_prefs` so the overlay and the main window cannot overwrite
/// each other with stale copies.
#[tauri::command(async)]
pub fn set_overlay_opacity(app: AppHandle, value: f32, save: bool) -> Res<()> {
    if !value.is_finite() {
        return Err("Opacity must be a number.".into());
    }
    shell::set_overlay_opacity(&app, value, save);
    Ok(())
}

/// Native Copy / Select all menu for selectable text (the web view's own menu is suppressed).
#[tauri::command(async)]
pub fn show_context_menu(
    app: AppHandle,
    window: tauri::WebviewWindow,
    has_selection: bool,
) -> Res<()> {
    use tauri::menu::{Menu, MenuItem};
    let label = window.label().to_string();
    let copy = MenuItem::with_id(
        &app,
        format!("ctx-copy:{label}"),
        "Copy",
        has_selection,
        None::<&str>,
    )
    .map_err(msg)?;
    let all = MenuItem::with_id(
        &app,
        format!("ctx-all:{label}"),
        "Select all",
        true,
        None::<&str>,
    )
    .map_err(msg)?;
    // A native menu activates its window, so the overlay shows one only in focus mode (where
    // it already has focus); otherwise its More menu has the same actions.
    if label == shell::OVERLAY && !shell::is_focus_mode() {
        return Ok(());
    }
    let menu = Menu::with_items(&app, &[&copy, &all]).map_err(msg)?;
    menu.popup(window.as_ref().window()).map_err(msg)
}

/// Handles a click on the menu above: runs the matching edit command in that window.
pub fn on_menu_event(app: &AppHandle, id: &str) {
    let Some((action, label)) = id.split_once(':') else {
        return;
    };
    let Some(w) = app.get_webview_window(label) else {
        return;
    };
    let js = match action {
        "ctx-copy" => "document.execCommand('copy')",
        "ctx-all" => {
            "(()=>{const t=(window.__ctxTarget||document.body);const r=document.createRange();r.selectNodeContents(t);const s=getSelection();s.removeAllRanges();s.addRange(r)})()"
        }
        _ => return,
    };
    let _ = w.eval(js);
}

/// Magic-number check: PNG, JPEG, or WebP (`RIFF....WEBP`).
fn is_supported_image(b: &[u8]) -> bool {
    b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
        || b.starts_with(&[0xFF, 0xD8, 0xFF])
        || (b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP")
}

#[tauri::command]
pub fn set_editor_focus(app: AppHandle, focused: bool) {
    // Overlay focus mode (see `shell::set_focus_mode`): the page asks for it only on an
    // explicit keyboard request and ends it on Esc or send. Clicks never call this.
    shell::set_focus_mode(&app, focused);
}

#[tauri::command]
pub fn hide_overlay(app: AppHandle) {
    shell::hide_overlay(&app);
}

#[tauri::command]
pub fn show_main_window(app: AppHandle) {
    shell::show_main(&app);
}

/// Quits the app: cancels the engine (audio, transcription, answers) first, then exits.
#[tauri::command]
pub fn quit_app(app: AppHandle, state: S<'_>) {
    shell::quit(&app, &state);
}

/// Answer text size from the overlay's A-/A+ (clamped, saved, pushed to both windows).
#[tauri::command(async)]
pub fn set_answer_font(app: AppHandle, px: u8) {
    shell::set_answer_font(&app, px);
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

/// Raw request body = file bytes; the percent-encoded name travels in `x-doc-name`.
#[tauri::command]
pub async fn import_document(state: S<'_>, request: Request<'_>) -> Res<ContextDocument> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("Couldn't import the document: no file data was sent.".into());
    };
    if bytes.len() > MAX_DOC_BYTES {
        return Err(
            "That file is larger than 10 MB. Choose a smaller file or paste the text instead."
                .into(),
        );
    }
    let raw = request
        .headers()
        .get("x-doc-name")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("document");
    let name = percent_encoding::percent_decode_str(raw)
        .decode_utf8_lossy()
        .into_owned();
    import_named(&state, name, bytes.clone()).await
}

async fn import_named(state: &AppState, name: String, bytes: Vec<u8>) -> Res<ContextDocument> {
    let kind = guess_kind(&name);
    let doc = tauri::async_runtime::spawn_blocking(move || {
        proctal_core::import::import_bytes(&name, &bytes, kind)
    })
    .await
    .map_err(msg)?
    .map_err(msg)?;
    let saved = doc.clone();
    state
        .with_documents(|store| Ok((store.upsert(saved)?, ())))
        .map_err(msg)?;
    Ok(doc)
}

/// Opens the system file picker (dialog plugin), reads the chosen files here and imports them.
/// An empty list means the picker was cancelled.
#[tauri::command]
pub async fn pick_documents(app: AppHandle, state: S<'_>) -> Res<Vec<ContextDocument>> {
    let picker = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        picker
            .dialog()
            .file()
            .set_title("Import documents")
            .add_filter("Documents", &["pdf", "docx", "txt", "md"])
            .blocking_pick_files()
    })
    .await
    .map_err(msg)?;
    let mut out = Vec::new();
    for file in picked.unwrap_or_default() {
        let path = file.into_path().map_err(msg)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document".into());
        if std::fs::metadata(&path).map_err(msg)?.len() > MAX_DOC_BYTES as u64 {
            return Err(
                "That file is larger than 10 MB. Choose a smaller file or paste the text instead."
                    .into(),
            );
        }
        let bytes = std::fs::read(&path).map_err(msg)?;
        out.push(import_named(&state, name, bytes).await?);
    }
    Ok(out)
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
    let id = if doc.id.trim().is_empty() {
        None
    } else {
        Some(Uuid::parse_str(doc.id.trim()).map_err(msg)?)
    };
    let out = state
        .with_documents(|store| {
            let (out, docs) =
                store.save_input(id, doc.title, doc.kind, doc.text, doc.imported_at)?;
            Ok((docs, out))
        })
        .map_err(msg)?;
    Ok(out)
}

#[tauri::command(async)]
pub fn delete_document(state: S<'_>, id: String) -> Res<()> {
    let id = Uuid::parse_str(&id).map_err(msg)?;
    state
        .with_documents(|store| Ok((store.remove(id)?, ())))
        .map_err(msg)
}

// ---- History ----

#[tauri::command(async)]
pub fn list_history(state: S<'_>, query: Option<String>) -> Res<Vec<HistoryEntry>> {
    state
        .history
        .search(query.as_deref().unwrap_or(""), 0, usize::MAX)
        .map_err(msg)
}

#[tauri::command(async)]
pub fn delete_history(state: S<'_>, id: String) -> Res<()> {
    state
        .history
        .delete(Uuid::parse_str(&id).map_err(msg)?)
        .map_err(msg)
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
