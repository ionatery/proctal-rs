//! Declares every app command so Tauri generates `allow-<command>` permissions; the
//! per-window capability files (`capabilities/*.json`) then list only what each window uses.

const COMMANDS: &[&str] = &[
    "perform",
    "subscribe_events",
    "subscribe_phase",
    "subscribe_levels",
    "get_prefs",
    "set_prefs",
    "open_link",
    "secret_set",
    "secret_has",
    "test_connection",
    "capture_screen",
    "add_image",
    "set_editor_focus",
    "hide_overlay",
    "show_main_window",
    "quit_app",
    "set_answer_font",
    "list_devices",
    "list_documents",
    "import_document",
    "save_document",
    "delete_document",
    "list_history",
    "delete_history",
    "clear_history",
    "permission_status",
    "request_permission",
    "set_overlay_opacity",
    "pick_documents",
    "show_context_menu",
    "get_image_bytes",
    "reorder_images",
    "copy_text",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
