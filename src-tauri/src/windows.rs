//! Window creation and overlay behaviour.
//!
//! Windows overlay: `focusable(false)` (tao maps it to WS_EX_NOACTIVATE), a subclass that
//! answers WM_MOUSEACTIVATE with MA_NOACTIVATE, and `SW_SHOWNOACTIVATE`. The overlay becomes
//! focusable only while the question editor is focused. After creation, tao's flags say
//! "visible, not focusable" forever and we never call tao's show/hide/set_focusable on the
//! overlay: a tao style diff while its flags disagree with reality strips WS_VISIBLE. We
//! toggle WS_EX_NOACTIVATE and visibility with raw Win32 calls, never call `set_focus` on
//! show, and never use
//! content protection or display affinity: the overlay is visible to screen capture.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, WebviewWindowBuilder};

use crate::security;

pub const OVERLAY: &str = "overlay";
pub const MAIN: &str = "main";

/// True while the question editor needs real activation.
static EDITOR_FOCUS: AtomicBool = AtomicBool::new(false);

/// Builds every window declared in `tauri.conf.json` (`create: false`) so each gets the
/// navigation guard and new-window denial, which config-created windows cannot have.
pub fn create_all(app: &AppHandle, reduce_transparency: bool) -> tauri::Result<()> {
    let configs = app.config().app.windows.clone();
    for cfg in &configs {
        let mut b = WebviewWindowBuilder::from_config(app, cfg)?;
        b = security::harden(b);
        b = b.on_page_load(move |w, payload| {
            if payload.event() == PageLoadEvent::Finished && reduce_transparency {
                let _ = w.eval("document.documentElement.setAttribute('data-reduce-transparency','')");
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
            // TODO(M0.5-mac): convert to NSPanel (non-activating), floating level,
            // can_join_all_spaces | full_screen_auxiliary | ignores_cycle; canBecomeKey toggled
            // with the editor.
            #[cfg(target_os = "macos")]
            let _ = &w;
        }
    }
    Ok(())
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn show_overlay(app: &AppHandle) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(w) = app2.get_webview_window(OVERLAY) else { return };
        #[cfg(windows)]
        win::show_no_activate(&w);
        // No set_focus here, ever.
        #[cfg(not(windows))]
        let _ = w.show();
    });
}

pub fn hide_overlay(app: &AppHandle) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(w) = app2.get_webview_window(OVERLAY) else { return };
        EDITOR_FOCUS.store(false, Ordering::SeqCst);
        #[cfg(windows)]
        {
            win::set_no_activate(&w, true);
            win::hide(&w);
        }
        #[cfg(not(windows))]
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

/// `true`: the overlay becomes focusable and takes focus (typing in the editor).
/// `false`: back to non-activating.
pub fn set_editor_focus(app: &AppHandle, focused: bool) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(w) = app2.get_webview_window(OVERLAY) else { return };
        EDITOR_FOCUS.store(focused, Ordering::SeqCst);
        // Windows: toggle WS_EX_NOACTIVATE directly; never tao's set_focusable (see create_all).
        #[cfg(windows)]
        win::set_no_activate(&w, !focused);
        #[cfg(not(windows))]
        if let Err(e) = w.set_focusable(focused) {
            tracing::warn!(error = %e, "set_focusable failed");
        }
        if focused {
            let _ = w.set_focus();
        }
    });
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;

    use tauri::WebviewWindow;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, ShowWindow, GWL_EXSTYLE, MA_NOACTIVATE, SW_HIDE,
        SW_SHOWNOACTIVATE, WM_MOUSEACTIVATE, WM_NCDESTROY, WS_EX_NOACTIVATE,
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
        }
    }
}
