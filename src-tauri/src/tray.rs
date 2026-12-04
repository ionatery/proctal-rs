//! System tray menu.

use std::sync::Arc;

use proctal_core::UserAction;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};

use crate::shell;
use crate::state::AppState;

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let overlay = MenuItem::with_id(app, "show_overlay", "Show overlay", true, None::<&str>)?;
    let main = MenuItem::with_id(app, "open_main", "Open Proctal", true, None::<&str>)?;
    let practice = MenuItem::with_id(app, "practice", "Start practice", true, None::<&str>)?;
    let listen = MenuItem::with_id(app, "listen", "Listen", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&overlay, &main, &practice, &listen, &sep, &quit])?;

    let mut b = TrayIconBuilder::with_id("proctal")
        .tooltip("Proctal")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| {
            let state = || app.state::<Arc<AppState>>().inner().clone();
            match event.id().as_ref() {
                "show_overlay" => shell::show_overlay(app),
                "open_main" => shell::show_main(app),
                "practice" => state().perform(UserAction::StartPractice {
                    count: None,
                    mix: None,
                }),
                "listen" => state().perform(UserAction::ToggleListening),
                "quit" => {
                    state().engine.shutdown();
                    app.exit(0);
                }
                _ => {}
            }
        });
    if let Some(icon) = app.default_window_icon() {
        b = b.icon(icon.clone());
    }
    b.build(app)?;
    Ok(())
}
