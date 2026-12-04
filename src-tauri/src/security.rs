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
        "https"
            if url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none() =>
        {
            Some(url)
        }
        "mailto" => Some(url),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nav(s: &str) -> bool {
        navigation_allowed(&Url::parse(s).unwrap())
    }

    #[test]
    fn navigation_allows_only_app_origins() {
        assert!(nav("http://tauri.localhost/index.html"));
        assert!(nav("tauri://localhost/overlay.html"));
        assert!(nav("http://isolation.localhost/index.html"));
        assert!(nav("about:blank"));
        assert!(!nav("https://example.com/"));
        assert!(!nav("http://tauri.localhost.evil.com/"));
        assert!(!nav("file:///c:/windows/win.ini"));
        assert!(!nav("javascript:alert(1)"));
    }

    #[test]
    fn links_are_https_or_mailto_without_credentials() {
        assert!(validate_link("https://example.com/a?b=1").is_some());
        assert!(validate_link("  https://example.com ").is_some());
        assert!(validate_link("mailto:a@example.com").is_some());
        assert!(validate_link("http://example.com").is_none());
        assert!(validate_link("https://user:pw@example.com").is_none());
        assert!(validate_link("https://user@example.com").is_none());
        assert!(validate_link("file:///etc/passwd").is_none());
        assert!(validate_link("javascript:alert(1)").is_none());
        assert!(validate_link("not a url").is_none());
    }
}
