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
mod nav;
mod security;
mod shell;
mod state;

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
            commands::quit_app,
            commands::set_answer_font,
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
            commands::copy_text,
        ])
        .on_menu_event(|app, ev| commands::on_menu_event(app, ev.id().as_ref()))
        .setup(|app| {
            let guard = logging::init(app.handle());
            app.manage(guard);

            let platform = proctal_platform::platform();
            let state = state::AppState::new(app.handle(), platform)?;
            let state = Arc::new(state);
            app.manage(state.clone());

            shell::create_all(app.handle(), state.reduce_transparency())?;
            let prefs = state.prefs_snapshot();
            shell::apply_screen_share_privacy(app.handle(), prefs.screen_share_privacy);
            shell::apply_overlay_alpha(app.handle(), prefs.overlay_opacity);
            shell::restore_overlay_bounds(app.handle(), prefs.overlay_bounds);
            if let Err(e) = hotkeys::apply(app.handle(), &prefs.hotkeys) {
                tracing::warn!(error = %e, "hotkeys not fully registered");
            }

            shell::show_main(app.handle());
            shell::show_overlay(app.handle());
            Ok(())
        });

    let app = match builder.build(tauri::generate_context!()) {
        Ok(app) => app,
        Err(e) => {
            tracing::error!(error = %e, "tauri build failed");
            eprintln!("error while running Proctal: {e}");
            return;
        }
    };
    app.run(|app, event| {
        // macOS: a Dock click reopens the app; with no tray, this is how the main window
        // comes back after it was closed. VERIFY: fires for a Dock click while only the
        // overlay panel is visible.
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = event {
            shell::show_main(app);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
}
