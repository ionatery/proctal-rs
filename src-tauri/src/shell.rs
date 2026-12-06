//! Window creation and overlay behaviour.
//!
//! Windows overlay: `focusable(false)` (tao maps it to WS_EX_NOACTIVATE), a subclass that
//! answers WM_MOUSEACTIVATE with MA_NOACTIVATE, and `SW_SHOWNOACTIVATE`. By default the
//! overlay is click-through (the mouse reaches the window underneath) and see-through, and
//! showing it or adjust mode never activates it. It becomes clickable and takes keyboard focus
//! only in "overlay focus mode" (the `focus_overlay` shortcut, or Enter on Ask in navigate
//! mode), which is transient: it ends on the shortcut, Esc, sending a question, hiding the
//! overlay, or the user switching to another app, and is never saved. macOS: a non-activating NSPanel that may
//! become key only in focus mode, so the user's app stays frontmost even while typing. Windows
//! has no such thing: typing needs the foreground, so focus mode takes it and gives it back to
//! the previous app when the mode ends. After creation, tao's flags say
//! "visible, not focusable" forever and we never call tao's show/hide/set_focusable on the
//! overlay: a tao style diff while its flags disagree with reality strips WS_VISIBLE. We
//! toggle WS_EX_NOACTIVATE and visibility with raw Win32 calls, never call `set_focus` on
//! show. Screen-capture exclusion (`screen_share_privacy`) is opt-in and changes only the
//! overlay's capture affinity, never its style, visibility or focus.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, WebviewWindowBuilder};

use std::sync::atomic::AtomicU64;
use std::time::Duration;

use proctal_core::WindowBounds;
use tauri::WebviewWindow;

use crate::geometry::{clamp_to_monitors, Rect};
use crate::state::AppState;
use crate::{adjust, glass, nav, security};

pub const OVERLAY: &str = "overlay";
pub const MAIN: &str = "main";

/// Debounce for saving the overlay's position and size.
const BOUNDS_DEBOUNCE: Duration = Duration::from_millis(500);
static BOUNDS_GEN: AtomicU64 = AtomicU64::new(0);

fn rect_of(w: &WebviewWindow) -> Option<Rect> {
    let p = w.outer_position().ok()?;
    let s = w.outer_size().ok()?;
    Some(Rect {
        x: p.x,
        y: p.y,
        w: s.width,
        h: s.height,
    })
}

fn monitor_rects(app: &AppHandle) -> Vec<Rect> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let wa = m.work_area();
            Rect {
                x: wa.position.x,
                y: wa.position.y,
                w: wa.size.width,
                h: wa.size.height,
            }
        })
        .collect()
}

/// Puts the overlay back where the user left it, clamped onto a visible monitor. Off-screen
/// (a monitor was unplugged) or no saved bounds: the default placement stays.
pub fn restore_overlay_bounds(app: &AppHandle, saved: Option<WindowBounds>) {
    let (Some(b), Some(w)) = (saved, app.get_webview_window(OVERLAY)) else {
        return;
    };
    let want = Rect {
        x: b.x,
        y: b.y,
        w: b.width,
        h: b.height,
    };
    match clamp_to_monitors(want, &monitor_rects(app)) {
        Some(r) => adjust::set_bounds(&w, r),
        None => tracing::info!("saved overlay bounds are off-screen; using the default placement"),
    }
}

/// Moves or resizes the overlay with `f(current, scale_factor)`, kept on screen.
pub fn transform_overlay(app: &AppHandle, f: impl FnOnce(Rect, f64) -> Rect) {
    let Some(w) = app.get_webview_window(OVERLAY) else {
        return;
    };
    let Some(cur) = rect_of(&w) else { return };
    let scale = w.scale_factor().unwrap_or(1.0);
    let next = clamp_to_monitors(f(cur, scale), &monitor_rects(app)).unwrap_or(cur);
    if next != cur {
        adjust::set_bounds(&w, next);
    }
}

/// Saves the overlay's bounds 500 ms after the last move or resize.
pub fn save_bounds_soon(app: &AppHandle) {
    let gen = BOUNDS_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(BOUNDS_DEBOUNCE);
        if BOUNDS_GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        let Some(w) = app.get_webview_window(OVERLAY) else {
            return;
        };
        if !w.is_visible().unwrap_or(false) {
            return;
        }
        let Some(r) = rect_of(&w) else { return };
        // A minimised or parked window reports far-off coordinates: not a position to keep.
        if r.x < -10_000 || r.y < -10_000 {
            return;
        }
        let Some(state) = app.try_state::<Arc<AppState>>() else {
            return;
        };
        let bounds = WindowBounds {
            x: r.x,
            y: r.y,
            width: r.w,
            height: r.h,
        };
        if let Err(e) = state.update_prefs(|p| p.overlay_bounds = Some(bounds)) {
            tracing::warn!(error = %e, "couldn't save the overlay bounds");
        }
    });
}

fn eval_all(app: &AppHandle, js: &str) {
    for label in [OVERLAY, MAIN] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.eval(js);
        }
    }
}

/// Applies the `screen_share_privacy` preference to the overlay: excluded from screen capture
/// when on, captured normally when off. Safe to call while the overlay is hidden.
pub fn apply_screen_share_privacy(app: &AppHandle, on: bool) {
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(unused_variables))]
    let Some(window) = app.get_webview_window(OVERLAY) else {
        return;
    };
    #[cfg(target_os = "macos")]
    {
        // Tauri maps this to NSWindow.sharingType: `.none` when on, `.readOnly` when off.
        if let Err(e) = window.set_content_protected(on) {
            tracing::warn!(error = %e, "couldn't apply the screen share privacy preference");
        }
    }
    #[cfg(windows)]
    win::set_capture_exclusion(&window, on);
}

/// Windows: hides Proctal's own windows from screen capture (`on`) around a screenshot, or puts
/// back the normal state (the overlay follows `screen_share_privacy`, the main window is
/// captured). Runs on the main thread and waits for it. macOS filters them in the capture.
#[cfg(windows)]
pub async fn exclude_own_windows_from_capture(app: &AppHandle, on: bool) {
    let privacy = app
        .try_state::<Arc<AppState>>()
        .is_some_and(|s| s.prefs_snapshot().screen_share_privacy);
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app2 = app.clone();
    let queued = app.run_on_main_thread(move || {
        if let Some(w) = app2.get_webview_window(OVERLAY) {
            win::set_capture_exclusion(&w, on || privacy);
        }
        if let Some(w) = app2.get_webview_window(MAIN) {
            win::set_capture_exclusion(&w, on);
        }
        let _ = tx.send(());
    });
    if queued.is_ok() {
        let _ = rx.await;
    }
}

/// Makes the whole overlay window see-through (glass, text and panels together) at `value`
/// (0.35..=1.0), so what is behind it shows through. Any thread; no focus or visibility change.
pub fn apply_overlay_alpha(app: &AppHandle, value: f32) {
    let v = value.clamp(adjust::OPACITY_MIN, 1.0);
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        #[cfg(windows)]
        if let Some(w) = app2.get_webview_window(OVERLAY) {
            win::set_alpha(&w, v);
        }
        #[cfg(target_os = "macos")]
        mac::set_alpha(&app2, v);
        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = (app2, v);
    });
}

/// Live-previews (and, with `save`, stores) the overlay opacity: the window alpha, plus an
/// event so the sliders in both windows follow.
pub fn set_overlay_opacity(app: &AppHandle, value: f32, save: bool) {
    let v = value.clamp(adjust::OPACITY_MIN, 1.0);
    apply_overlay_alpha(app, v);
    eval_all(
        app,
        &format!("window.dispatchEvent(new CustomEvent('proctal:opacity',{{detail:{v}}}))"),
    );
    if save {
        if let Some(state) = app.try_state::<Arc<AppState>>() {
            if let Err(e) = state.update_prefs(|p| p.overlay_opacity = v) {
                tracing::warn!(error = %e, "couldn't save the overlay opacity");
            }
        }
    }
}

/// Tells both windows the three text-size prefs (the overlay applies the answer and caption
/// sizes live; both apply the interface scale). Sent after every prefs save.
pub fn notify_prefs(app: &AppHandle, p: &proctal_core::AppPreferences) {
    eval_all(
        app,
        &format!(
            "window.dispatchEvent(new CustomEvent('proctal:prefs',{{detail:{{answer_font_px:{},caption_font_px:{},ui_scale_pct:{}}}}}))",
            p.answer_font_px, p.caption_font_px, p.ui_scale_pct
        ),
    );
}

/// Sets and saves the answer text size (clamped), then tells both windows. Used by the
/// overlay's A-/A+ buttons and the adjust-mode `[` / `]` keys.
pub fn set_answer_font(app: &AppHandle, px: u8) {
    let Some(state) = app.try_state::<Arc<AppState>>() else {
        return;
    };
    let px = px.clamp(
        proctal_core::store::FONT_PX_MIN,
        proctal_core::store::FONT_PX_MAX,
    );
    match state.update_prefs(|p| p.answer_font_px = px) {
        Ok(()) => notify_prefs(app, &state.prefs_snapshot()),
        Err(e) => tracing::warn!(error = %e, "couldn't save the answer text size"),
    }
}

/// Tells the overlay page that adjust mode started or ended (it shows the key hint).
pub fn notify_adjust(app: &AppHandle, active: bool) {
    if let Some(w) = app.get_webview_window(OVERLAY) {
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('proctal:adjust',{{detail:{{active:{active}}}}}))"));
    }
}

/// Tells the overlay page that navigate mode started or ended (it shows the key hint).
pub fn notify_nav_mode(app: &AppHandle, active: bool) {
    if let Some(w) = app.get_webview_window(OVERLAY) {
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('proctal:nav-mode',{{detail:{{active:{active}}}}}))"));
    }
}

/// Forwards one navigate-mode command (`next`, `prev`, `activate`, `up`, ...) to the overlay page.
/// `cmd` must be one of the fixed names from `nav::Cmd::name`.
pub fn notify_nav(app: &AppHandle, cmd: &str) {
    if let Some(w) = app.get_webview_window(OVERLAY) {
        let _ = w.eval(format!(
            "window.dispatchEvent(new CustomEvent('proctal:nav',{{detail:{{cmd:'{cmd}'}}}}))"
        ));
    }
}

/// Re-reads the OS "reduce transparency" setting (WebKit has no media query for it).
pub fn refresh_appearance(app: &AppHandle) {
    let Some(state) = app.try_state::<Arc<AppState>>() else {
        return;
    };
    let on = state.reduce_transparency();
    eval_all(
        app,
        &format!("document.documentElement.toggleAttribute('data-reduce-transparency',{on})"),
    );
}

/// True while overlay focus mode is on: the overlay may take keyboard focus.
static EDITOR_FOCUS: AtomicBool = AtomicBool::new(false);

/// Windows: the other app's window that was in front when focus mode started.
#[cfg(windows)]
static PREV_FOREGROUND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// True while overlay focus mode is on.
pub fn is_focus_mode() -> bool {
    EDITOR_FOCUS.load(Ordering::SeqCst)
}

/// The state the last request asked for, flipped on the calling thread so two quick presses
/// of the shortcut never both read the same (not yet applied) state.
static FOCUS_TARGET: AtomicBool = AtomicBool::new(false);

pub fn toggle_focus_mode(app: &AppHandle) {
    let on = !FOCUS_TARGET.fetch_xor(true, Ordering::SeqCst);
    apply_focus_mode(app, on);
}

/// Tells the overlay page that focus mode started (it focuses a text field, opening Ask if
/// none is open) or ended (it drops focus).
fn notify_focus_mode(app: &AppHandle, active: bool) {
    if let Some(w) = app.get_webview_window(OVERLAY) {
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('proctal:focus-mode',{{detail:{{active:{active}}}}}))"));
    }
}

/// Builds every window declared in `tauri.conf.json` (`create: false`) so each gets the
/// navigation guard and new-window denial, which config-created windows cannot have.
pub fn create_all(app: &AppHandle, reduce_transparency: bool) -> tauri::Result<()> {
    let configs = app.config().app.windows.clone();
    for cfg in &configs {
        let mut b = WebviewWindowBuilder::from_config(app, cfg)?;
        b = security::harden(b);
        // The glass mode is known only after the window exists; setup runs on the main thread,
        // so no page-load event can fire before the cell is filled.
        let glass_mode = Arc::new(Mutex::new(glass::NONE));
        let glass_cell = glass_mode.clone();
        b = b.on_page_load(move |w, payload| {
            if payload.event() == PageLoadEvent::Finished {
                if reduce_transparency {
                    let _ = w.eval(
                        "document.documentElement.setAttribute('data-reduce-transparency','')",
                    );
                }
                let mode = glass_cell.lock().map(|m| *m).unwrap_or(glass::NONE);
                let _ = w.eval(format!("document.documentElement.dataset.glass='{mode}'"));
            }
        });
        // Debug builds only: `PROCTAL_CDP_PORT=9222` exposes the WebView2 DevTools protocol
        // for automated UI tests. Every webview must get identical args (shared environment).
        #[cfg(all(debug_assertions, windows))]
        if let Ok(port) = std::env::var("PROCTAL_CDP_PORT") {
            if port.parse::<u16>().is_ok() {
                b = b.additional_browser_args(&format!(
                    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --remote-debugging-port={port}"
                ));
            }
        }
        let is_overlay = cfg.label == OVERLAY;
        // macOS main window: transparent so the sidebar's vibrancy shows (UI paints the rest solid).
        #[cfg(target_os = "macos")]
        if !is_overlay {
            b = b.transparent(true);
        }
        if is_overlay {
            b = b.focusable(false).focused(false);
            // Windows: tao must believe the overlay is visible for its whole life. If its
            // VISIBLE flag is false while we show the window with raw Win32 calls, any later
            // tao style diff strips WS_VISIBLE (the "Ask hides the overlay" bug) and tao's
            // hide()/set_focus() become no-ops. So tao shows it once, without activation
            // (`focused(false)` → SW_SHOWNOACTIVATE), and we hide it right away with SW_HIDE.
            // From then on, visibility and WS_EX_NOACTIVATE are managed only in `win`.
            #[cfg(windows)]
            {
                b = b.visible(true);
            }
        }
        let w = b.build()?;
        if is_overlay {
            #[cfg(windows)]
            {
                win::install_subclass(&w);
                win::hide(&w);
            }
        }
        // Native glass goes on after creation (and after the Windows hide above) and never
        // touches focus or visibility.
        let mode = glass::apply(&w, is_overlay, reduce_transparency);
        if let Ok(mut m) = glass_mode.lock() {
            *m = mode;
        };
        if !is_overlay {
            install_main_close(&w);
        } else {
            let app = app.clone();
            w.on_window_event(move |ev| {
                if matches!(
                    ev,
                    tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_)
                ) {
                    save_bounds_soon(&app);
                }
            });
        }
        #[cfg(target_os = "macos")]
        if is_overlay {
            mac::make_overlay_panel(&w);
        }
    }
    Ok(())
}

/// Closing the main window (X, Alt+F4, Cmd+W) hides it instead of destroying it, on every OS,
/// so the overlay's "Open Proctal", a second launch, the macOS Dock icon and `show_main_window`
/// can always bring it back. The app quits only through `quit_app` (the "Quit Proctal" items).
fn install_main_close(w: &tauri::WebviewWindow) {
    let app = w.app_handle().clone();
    let win = w.clone();
    w.on_window_event(move |ev| {
        if let tauri::WindowEvent::Focused(true) = ev {
            refresh_appearance(&app);
        }
        if let tauri::WindowEvent::CloseRequested { api, .. } = ev {
            api.prevent_close();
            let _ = win.hide();
        }
    });
}

/// Cancels the engine cleanly, ends adjust mode (releases its global keys), then exits.
pub fn quit(app: &AppHandle, state: &AppState) {
    adjust::exit(app);
    nav::exit(app);
    state.engine.shutdown();
    app.exit(0);
}

pub fn show_main(app: &AppHandle) {
    // Navigate/adjust keys (Tab, Enter, Space, arrows) are global; release them before the
    // user starts typing in the main window.
    crate::nav::exit(app);
    adjust::exit(app);
    set_focus_mode(app, false);
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn show_overlay(app: &AppHandle) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        #[cfg_attr(not(windows), allow(unused_variables))]
        let Some(w) = app2.get_webview_window(OVERLAY) else {
            return;
        };
        #[cfg(windows)]
        {
            win::show_no_activate(&w);
            // Re-assert alpha and click-through in case a tao style diff dropped them.
            if let Some(state) = app2.try_state::<Arc<AppState>>() {
                win::set_alpha(&w, state.prefs_snapshot().overlay_opacity);
            }
        }
        #[cfg(target_os = "macos")]
        mac::show_panel(&app2);
        // No set_focus here, ever.
        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = w.show();
        refresh_appearance(&app2);
    });
}

pub fn hide_overlay(app: &AppHandle) {
    adjust::exit(app);
    nav::exit(app);
    set_focus_mode(app, false);
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        #[cfg_attr(not(windows), allow(unused_variables))]
        let Some(w) = app2.get_webview_window(OVERLAY) else {
            return;
        };
        #[cfg(windows)]
        {
            win::set_no_activate(&w, true);
            win::hide(&w);
        }
        #[cfg(target_os = "macos")]
        mac::hide_panel(&app2);
        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = w.hide();
    });
}

pub fn toggle_overlay(app: &AppHandle) {
    match app.get_webview_window(OVERLAY) {
        Some(w) if w.is_visible().unwrap_or(false) => hide_overlay(app),
        Some(_) => show_overlay(app),
        None => {}
    }
}

/// Overlay focus mode. `true`: the overlay becomes keyable so typing goes into it (macOS:
/// the panel becomes key without activating Proctal; Windows: it takes the foreground, and the
/// previous app's window is remembered). `false`: back to non-activating, and on Windows the
/// remembered window gets the foreground back if the overlay still has it. Transient, never
/// saved. Ends navigate and adjust mode: their global Tab/Enter/arrow keys would eat typing.
pub fn set_focus_mode(app: &AppHandle, on: bool) {
    FOCUS_TARGET.store(on, Ordering::SeqCst);
    apply_focus_mode(app, on);
}

fn apply_focus_mode(app: &AppHandle, on: bool) {
    if on {
        nav::exit(app);
        adjust::exit(app);
        show_overlay(app);
    }
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        #[cfg_attr(not(windows), allow(unused_variables))]
        let Some(w) = app2.get_webview_window(OVERLAY) else {
            return;
        };
        let was = EDITOR_FOCUS.swap(on, Ordering::SeqCst);
        if was == on {
            return;
        }
        // Windows: toggle WS_EX_NOACTIVATE directly; never tao's set_focusable (see create_all).
        #[cfg(windows)]
        if on {
            PREV_FOREGROUND.store(win::foreground_except(&w).unwrap_or(0), Ordering::SeqCst);
            win::refresh_ex_style(&w); // clickable
            win::set_no_activate(&w, false);
        } else {
            win::set_no_activate(&w, true);
            win::refresh_ex_style(&w); // click-through again
            win::restore_foreground(&w, PREV_FOREGROUND.swap(0, Ordering::SeqCst));
        }
        // macOS: NSWindow.ignoresMouseEvents (no style diff involved there).
        #[cfg(target_os = "macos")]
        if let Err(e) = w.set_ignore_cursor_events(!on) {
            tracing::warn!(error = %e, "set_ignore_cursor_events failed");
        }
        // macOS: canBecomeKey toggle (Spotlight pattern); never set_focus or activation.
        #[cfg(target_os = "macos")]
        mac::set_key(&app2, on);
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            if let Err(e) = w.set_focusable(on) {
                tracing::warn!(error = %e, "set_focusable failed");
            }
            if on {
                let _ = w.set_focus();
            }
        }
        notify_focus_mode(&app2, on);
    });
}

/// macOS overlay: a non-activating NSPanel (tauri-nspanel 2.1.1).
///
/// FALLBACK (PLAN risk 1, not built): tauri-nspanel converts the window with `object_setClass`,
/// which has reported activation leaks on newer macOS betas. If that bites, replace this module
/// with a small `objc2` `NSPanel` subclass (styleMask Borderless | NonactivatingPanel,
/// `canBecomeKeyWindow` backed by `CAN_KEY`, level floating, same collection behaviour) that
/// owns a `WKWebView` created by wry/tauri; keep these function signatures unchanged.
#[cfg(target_os = "macos")]
mod mac {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tauri::{AppHandle, WebviewWindow};
    use tauri_nspanel::{
        tauri_panel, CollectionBehavior, ManagerExt, PanelLevel, StyleMask, WebviewWindowExt,
    };

    use super::OVERLAY;

    /// Backs `canBecomeKeyWindow` of the overlay panel; true only while the editor is focused.
    static CAN_KEY: AtomicBool = AtomicBool::new(false);

    tauri_panel! {
        panel!(OverlayPanel {
            config: {
                can_become_key_window: CAN_KEY.load(Ordering::SeqCst),
                can_become_main_window: false,
                is_floating_panel: true
            }
        })
    }

    /// Converts the (hidden) overlay window into a non-activating panel. Main thread, once.
    pub fn make_overlay_panel(w: &WebviewWindow) {
        let panel = match w.to_panel::<OverlayPanel>() {
            Ok(p) => p,
            Err(e) => {
                tracing::error!(error = %e, "NSPanel conversion failed; overlay stays a normal window");
                return;
            }
        };
        // Add to the existing mask, never replace it.
        if let Err(e) = panel.add_style_mask(StyleMask::empty().nonactivating_panel().value()) {
            tracing::warn!(error = %e, "could not add NonactivatingPanel");
        }
        panel.set_level(PanelLevel::Floating.value());
        panel.set_collection_behavior(
            CollectionBehavior::new()
                .can_join_all_spaces()
                .full_screen_auxiliary()
                .ignores_cycle()
                .value(),
        );
        panel.set_hides_on_deactivate(false);
        panel.set_becomes_key_only_if_needed(true);
        // Click-through until focus mode (see `set_focus_mode`).
        if let Err(e) = w.set_ignore_cursor_events(true) {
            tracing::warn!(error = %e, "set_ignore_cursor_events failed");
        }
        panel.hide();
    }

    pub fn show_panel(app: &AppHandle) {
        if let Ok(p) = app.get_webview_panel(OVERLAY) {
            p.show(); // orderFrontRegardless: no activation, no set_focus.
        }
    }

    /// Whole-window alpha (NSWindow.alphaValue): content and vibrancy fade together.
    pub fn set_alpha(app: &AppHandle, value: f32) {
        if let Ok(p) = app.get_webview_panel(OVERLAY) {
            p.set_alpha_value(f64::from(value));
        }
    }

    pub fn hide_panel(app: &AppHandle) {
        CAN_KEY.store(false, Ordering::SeqCst);
        if let Ok(p) = app.get_webview_panel(OVERLAY) {
            p.resign_key_window();
            p.hide();
        }
    }

    /// Spotlight pattern: the panel may become key only while the editor needs typing.
    pub fn set_key(app: &AppHandle, focused: bool) {
        CAN_KEY.store(focused, Ordering::SeqCst);
        let Ok(p) = app.get_webview_panel(OVERLAY) else {
            return;
        };
        if focused {
            // VERIFY: a non-activating panel takes key status without activating the app.
            p.make_key_window();
        } else {
            p.resign_key_window();
        }
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU8, Ordering};

    use tauri::WebviewWindow;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongPtrW, IsWindow, SetForegroundWindow,
        SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowLongPtrW, ShowWindow,
        GWL_EXSTYLE, LWA_ALPHA, MA_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE,
        WDA_NONE, WM_MOUSEACTIVATE, WM_NCDESTROY, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TRANSPARENT,
    };

    use super::EDITOR_FOCUS;

    fn raw(w: &WebviewWindow) -> Option<HWND> {
        // Re-wrap the raw handle so it works whichever `windows` version tauri uses.
        let h = w.hwnd().ok()?;
        Some(HWND(h.0 as isize as *mut c_void))
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_MOUSEACTIVATE && !EDITOR_FOCUS.load(Ordering::SeqCst) {
            // WebView2 child windows forward WM_MOUSEACTIVATE to this top-level window.
            return LRESULT(MA_NOACTIVATE as isize);
        }
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), id);
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    pub fn install_subclass(w: &WebviewWindow) {
        let Some(hwnd) = raw(w) else { return };
        // SAFETY: hwnd is the live top-level window of `w`, subclassed from the UI thread
        // (setup runs there); the proc is a plain `extern "system"` fn.
        let ok = unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), 0x50_52_43, 0) };
        if !ok.as_bool() {
            tracing::warn!("SetWindowSubclass failed; overlay may activate on click");
        }
    }

    pub fn show_no_activate(w: &WebviewWindow) {
        if let Some(hwnd) = raw(w) {
            // SAFETY: valid HWND; called on the main thread.
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    pub fn hide(w: &WebviewWindow) {
        if let Some(hwnd) = raw(w) {
            // SAFETY: valid HWND of a live window.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    /// Excludes the window from screen capture (`WDA_EXCLUDEFROMCAPTURE`) or restores normal
    /// capture (`WDA_NONE`). Affects capture only; no style, visibility or focus change.
    pub fn set_capture_exclusion(w: &WebviewWindow, on: bool) {
        let Some(hwnd) = raw(w) else { return };
        let affinity = if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
        // SAFETY: valid HWND of a live top-level window owned by this process; any thread may call it.
        if let Err(e) = unsafe { SetWindowDisplayAffinity(hwnd, affinity) } {
            tracing::warn!(error = %e, "SetWindowDisplayAffinity failed");
        }
    }

    /// The overlay's alpha, 0..=255 (set by `set_alpha`).
    static ALPHA: AtomicU8 = AtomicU8::new(u8::MAX);

    /// Whole-window alpha: WS_EX_LAYERED + LWA_ALPHA (works with WebView2 and the DWM glass).
    pub fn set_alpha(w: &WebviewWindow, value: f32) {
        ALPHA.store(
            (value.clamp(0.0, 1.0) * 255.0).round() as u8,
            Ordering::SeqCst,
        );
        refresh_ex_style(w);
    }

    /// Applies the alpha and click-through state: outside focus mode the overlay is
    /// WS_EX_TRANSPARENT (mouse input goes to the window underneath, which needs WS_EX_LAYERED
    /// too). The layered style is dropped only when fully opaque and clickable, so the window
    /// then composes normally. Raw style edit, like `set_no_activate`: never tao's style diff.
    pub fn refresh_ex_style(w: &WebviewWindow) {
        let Some(hwnd) = raw(w) else { return };
        let alpha = ALPHA.load(Ordering::SeqCst);
        let click_through = !EDITOR_FOCUS.load(Ordering::SeqCst);
        let layered = alpha < u8::MAX || click_through;
        // SAFETY: valid HWND of a live top-level window; main thread; read-modify-write of two
        // extended-style bits, then the layered attributes of that same window.
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let (lb, tb) = (WS_EX_LAYERED.0 as isize, WS_EX_TRANSPARENT.0 as isize);
            let mut new = if layered { ex | lb } else { ex & !lb };
            new = if click_through { new | tb } else { new & !tb };
            if new != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
            }
            if layered {
                if let Err(e) = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA) {
                    tracing::warn!(error = %e, "SetLayeredWindowAttributes failed");
                }
            }
        }
    }

    /// The foreground window unless it is `w` itself (it may be Proctal's main window), as a
    /// raw handle.
    pub fn foreground_except(w: &WebviewWindow) -> Option<isize> {
        let own = raw(w)?;
        // SAFETY: plain Win32 query.
        let h = unsafe { GetForegroundWindow() };
        (!h.0.is_null() && h != own).then_some(h.0 as isize)
    }

    /// Gives the foreground back to `prev` (a handle from `foreground_of_other_process`), but
    /// only while the overlay still has it: if the user already moved to another app, leave
    /// them there.
    pub fn restore_foreground(w: &WebviewWindow, prev: isize) {
        let Some(hwnd) = raw(w) else { return };
        let prev = HWND(prev as *mut c_void);
        // SAFETY: plain Win32 calls; `prev` is checked with IsWindow before use, and a stale
        // handle only makes SetForegroundWindow fail.
        unsafe {
            if prev.0.is_null() || GetForegroundWindow() != hwnd || !IsWindow(Some(prev)).as_bool()
            {
                return;
            }
            let _ = SetForegroundWindow(prev);
        }
    }

    /// Sets or clears WS_EX_NOACTIVATE without going through tao's style diff.
    pub fn set_no_activate(w: &WebviewWindow, on: bool) {
        let Some(hwnd) = raw(w) else { return };
        // SAFETY: valid HWND; GWL_EXSTYLE read-modify-write of a single bit.
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let bit = WS_EX_NOACTIVATE.0 as isize;
            let new = if on { ex | bit } else { ex & !bit };
            if new != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
            }
            if !on {
                // Focus mode started from a key press (the shortcut), so Windows lets this
                // process take the foreground; typing goes nowhere else on Windows.
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}
