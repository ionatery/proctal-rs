//! Proctal desktop shell: a thin adapter between the webviews and `proctal-core`.
//! No business logic lives here (PLAN section 3).

mod adjust;
mod commands;
mod geometry;
mod glass;
mod hotkeys;
mod hub;
mod images;
mod logging;
mod security;
mod shell;
mod state;
mod tray;

use std::sync::Arc;

use tauri::Manager;

pub fn run() {
    proctal_core::providers::ws::install_crypto_provider();
    // Must be the first plugin: a second launch shows the first instance's main window.
    let builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            shell::show_main(app);
        }));
    #[cfg(target_os = "macos")]
    let builder = builder.plugin(tauri_nspanel::init());
    let builder = builder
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
            commands::add_image,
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
            commands::set_overlay_opacity,
            commands::pick_documents,
            commands::show_context_menu,
            commands::get_image_bytes,
            commands::reorder_images,
        ])
        .on_menu_event(|app, ev| commands::on_menu_event(app, ev.id().as_ref()))
        .setup(|app| {
            let guard = logging::init(app.handle());
            app.manage(guard);

            let platform = proctal_platform::platform();
            let state = state::AppState::new(app.handle(), platform)?;
            let state = Arc::new(state);
            app.manage(state.clone());

            // Menu-bar app by default (also LSUIElement); show_main switches to Regular.
            #[cfg(target_os = "macos")]
            shell::mac_init_policy(app.handle());

            shell::create_all(app.handle(), state.reduce_transparency())?;
            shell::restore_overlay_bounds(app.handle(), state.prefs_snapshot().overlay_bounds);
            if let Err(e) = hotkeys::apply(app.handle(), &state.prefs_snapshot().hotkeys) {
                tracing::warn!(error = %e, "hotkeys not fully registered");
            }
            tray::create(app.handle())?;

            shell::show_main(app.handle());
            shell::show_overlay(app.handle());
            Ok(())
        });

    if let Err(e) = builder.run(tauri::generate_context!()) {
        tracing::error!(error = %e, "tauri run failed");
        eprintln!("error while running Proctal: {e}");
    }
}
