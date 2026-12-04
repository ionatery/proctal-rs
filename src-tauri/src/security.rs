//! Navigation allow-list, new-window denial and link validation (PLAN section 6).

use tauri::webview::NewWindowResponse;
use tauri::{Runtime, WebviewWindowBuilder};
use url::Url;

/// True for the app's own origins. The dev server URL is allowed in debug builds only.
pub fn navigation_allowed(url: &Url) -> bool {
    match url.scheme() {
        // Windows: http://tauri.localhost; macOS/Linux: tauri://localhost.
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" if url.host_str() == Some("tauri.localhost") => true,
        // Isolation pattern frame.
        "isolation" => true,
        "http" | "https" if url.host_str() == Some("isolation.localhost") => true,
        "about" => url.as_str() == "about:blank",
        #[cfg(debug_assertions)]
        "http" => url.host_str() == Some("localhost") && url.port() == Some(1420),
        _ => false,
    }
}

pub fn harden<'a, R: Runtime, M: tauri::Manager<R>>(
    b: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    b.on_navigation(|url| {
        let ok = navigation_allowed(url);
        if !ok {
            tracing::warn!(scheme = url.scheme(), host = ?url.host_str(), "navigation blocked");
        }
        ok
    })
    .on_new_window(|url, _features| {
        tracing::warn!(scheme = url.scheme(), "new window denied");
        NewWindowResponse::Deny
    })
}

/// Only `https:` and `mailto:` links may be opened (re-validated here, after the UI did).
pub fn validate_link(raw: &str) -> Option<Url> {
    let url = Url::parse(raw.trim()).ok()?;
    match url.scheme() {
        "https" if url.host_str().is_some() && url.username().is_empty() && url.password().is_none() => Some(url),
        "mailto" => Some(url),
        _ => None,
    }
}
