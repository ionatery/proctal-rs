//! Native window glass and the `data-glass` contract with the UI.
//!
//! Each webview gets `document.documentElement.dataset.glass` set on page load to one of
//! `"liquid" | "vibrancy" | "mica" | "acrylic" | "none"` (per window, so the overlay and the
//! main window can differ). `"none"` is also used when reduce-transparency is on: no native
//! effect is applied then.
//!
//! macOS: overlay = real Liquid Glass (NSGlassEffectView, macOS 26+, cargo feature
//! `liquid-glass`) else HUD vibrancy; main window = Sidebar vibrancy over a transparent window
//! (the UI paints the content area solid and leaves the sidebar transparent).
//! Windows: overlay = Mica (Win11) else Acrylic (Win10); main window = none.
//!
//! Liquid Glass approach: `window_vibrancy::apply_liquid_glass` (0.8.1) rather than
//! `tauri-plugin-liquid-glass`. One dependency we already need for vibrancy and Mica, only the
//! public `Regular`/`Clear` NSGlassEffectView styles, and a built-in runtime AppKit version check
//! that returns `Err` on macOS < 26, which is our fallback trigger.
//!
//! This module never touches focus or visibility.

use tauri::WebviewWindow;

#[allow(dead_code)]
pub const LIQUID: &str = "liquid";
#[allow(dead_code)]
pub const VIBRANCY: &str = "vibrancy";
#[allow(dead_code)]
pub const MICA: &str = "mica";
#[allow(dead_code)]
pub const ACRYLIC: &str = "acrylic";
pub const NONE: &str = "none";

/// Applies the native effect to a freshly created window and returns the mode to publish as
/// `data-glass`. Must be called on the main thread after the window exists.
pub fn apply(w: &WebviewWindow, is_overlay: bool, reduce_transparency: bool) -> &'static str {
    if reduce_transparency {
        return NONE;
    }
    platform(w, is_overlay)
}

#[cfg(target_os = "macos")]
fn platform(w: &WebviewWindow, is_overlay: bool) -> &'static str {
    use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

    if is_overlay {
        #[cfg(feature = "liquid-glass")]
        {
            use window_vibrancy::{apply_liquid_glass, LiquidGlassOptions, NSGlassEffectViewStyle};
            // VERIFY: radius should match the overlay's CSS corner radius.
            match apply_liquid_glass(
                w,
                LiquidGlassOptions::new(NSGlassEffectViewStyle::Regular).radius(16.0),
            ) {
                Ok(()) => return LIQUID,
                // UnsupportedPlatformVersion on macOS < 26: fall through to vibrancy.
                Err(e) => tracing::info!(error = %e, "liquid glass unavailable, using vibrancy"),
            }
        }
        // Active: the overlay is a non-activating panel, so the app is usually inactive.
        // VERIFY: HudWindow vs Popover look; swap here if HudWindow is too dark.
        return match apply_vibrancy(
            w,
            NSVisualEffectMaterial::HudWindow,
            Some(NSVisualEffectState::Active),
            Some(16.0),
        ) {
            Ok(()) => VIBRANCY,
            Err(e) => {
                tracing::warn!(error = %e, "overlay vibrancy failed");
                NONE
            }
        };
    }
    // Main window: whole-window Sidebar material; the UI keeps everything but the sidebar solid.
    match apply_vibrancy(
        w,
        NSVisualEffectMaterial::Sidebar,
        Some(NSVisualEffectState::Active),
        None,
    ) {
        Ok(()) => VIBRANCY,
        Err(e) => {
            tracing::warn!(error = %e, "main window vibrancy failed");
            NONE
        }
    }
}

#[cfg(windows)]
fn platform(w: &WebviewWindow, is_overlay: bool) -> &'static str {
    use window_vibrancy::{apply_acrylic, apply_mica};
    if !is_overlay {
        return NONE;
    }
    // Pure DWM attribute calls: no visibility or activation change.
    // apply_mica errors on builds < 22000 (Win10), which selects Acrylic.
    if apply_mica(w, None).is_ok() {
        return MICA;
    }
    match apply_acrylic(w, Some((18, 18, 18, 125))) {
        Ok(()) => ACRYLIC,
        Err(e) => {
            tracing::warn!(error = %e, "acrylic failed");
            NONE
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn platform(_w: &WebviewWindow, _is_overlay: bool) -> &'static str {
    NONE
}
