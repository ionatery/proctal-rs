//! Proctal desktop shell: a thin adapter between the webviews and `proctal-core`.
//! No business logic lives here (PLAN section 3).

mod commands;
mod hotkeys;
mod hub;
mod logging;
mod security;
mod state;
mod tray;
mod windows;

use std::sync::Arc;

use tauri::Manager;

pub fn run() {
    proctal_core::providers::realtime_check::install_crypto_provider();
    let builder = tauri::Builder::default()
        // Must be the first plugin: a second launch shows the first instance's main window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            windows::show_main(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(hotkeys::plugin())
        .invoke_handler(tauri::generate_handler![
            commands::perform,
            commands::subscribe_events,
            commands::subscribe_phase,
            commands::subscribe_levels,
            commands::get_prefs,
            commands::set_prefs,
            commands::open_link,
            commands::secret_set,
            commands::secret_has,
            commands::test_connection,
            commands::capture_screen,
            commands::set_editor_focus,
            commands::hide_overlay,
            commands::show_main_window,
            commands::list_devices,
            commands::list_documents,
            commands::import_document,
            commands::save_document,
            commands::delete_document,
            commands::list_history,
            commands::delete_history,
            commands::clear_history,
            commands::permission_status,
            commands::request_permission,
        ])
        .setup(|app| {
            let guard = logging::init(app.handle());
            app.manage(guard);

            let platform = proctal_platform::platform();
            let state = state::AppState::new(app.handle(), platform)?;
            let state = Arc::new(state);
            app.manage(state.clone());

            windows::create_all(app.handle(), state.reduce_transparency())?;
            if let Err(e) = hotkeys::apply(app.handle(), &state.prefs_snapshot().hotkeys) {
                tracing::warn!(error = %e, "hotkeys not fully registered");
            }
            tray::create(app.handle())?;

            // macOS-only work is deferred (NSPanel overlay, activation policy, vibrancy).
            #[cfg(target_os = "macos")]
            {
                // TODO(M0.5-mac): tauri-nspanel conversion, Accessory policy, vibrancy.
            }

            windows::show_main(app.handle());
            windows::show_overlay(app.handle());
            Ok(())
        });

    if let Err(e) = builder.run(tauri::generate_context!()) {
        tracing::error!(error = %e, "tauri run failed");
        eprintln!("error while running Proctal: {e}");
    }
}
