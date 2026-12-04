//! Shared WebSocket plumbing for realtime transcription (URL, auth request, IPv4-first
//! socket with the platform TLS verifier, error mapping) plus `check_realtime`, the
//! "Test connection" probe: open the socket, wait for the first server event, close.

use std::sync::{Arc, Once, OnceLock};
use std::time::{Duration, Instant};

use futures::StreamExt;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, Request};
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

use crate::providers::{auth_header, TranscriptionConnection};
use crate::{ProctalError, ProviderKind, Result};

static CRYPTO: Once = Once::new();

/// Installs the process-wide rustls crypto provider (ring; idempotent). reqwest and the
/// WebSocket both rely on it.
pub fn install_crypto_provider() {
    CRYPTO.call_once(|| {
        // Err means another provider was already installed, which is fine.
        // `ring` lacks post-quantum key exchange (hence the deprecation note); it is the lighter
        // build (no clang/cmake needed), and the endpoints here don't require PQ.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let _ = provider.install_default();
    });
}

/// TLS config shared by the WebSocket: the OS verifier (same one reqwest uses), so corporate
/// roots installed in the system store work for both.
fn tls_config() -> Result<Arc<rustls::ClientConfig>> {
    static CONFIG: OnceLock<std::result::Result<Arc<rustls::ClientConfig>, String>> =
        OnceLock::new();
    install_crypto_provider();
    CONFIG
        .get_or_init(|| {
            use rustls_platform_verifier::ConfigVerifierExt;
            rustls::ClientConfig::with_platform_verifier()
                .map(Arc::new)
                .map_err(|e| e.to_string())
        })
        .clone()
        .map_err(|e| ProctalError::Network(format!("TLS setup failed: {e}")))
}

/// `wss://<host>/openai/v1/realtime?intent=transcription` (Azure) or
/// `wss://api.openai.com/v1/realtime?intent=transcription` (OpenAI).
pub fn realtime_url(conn: &TranscriptionConnection) -> Result<String> {
    let host = conn
        .endpoint
        .host_str()
        .ok_or_else(|| ProctalError::InvalidEndpoint("missing host".into()))?;
    let path = match conn.provider {
        ProviderKind::Azure => "/openai/v1/realtime",
        ProviderKind::OpenAi => "/v1/realtime",
    };
    Ok(format!("wss://{host}{path}?intent=transcription"))
}

fn is_first_event(text: &str) -> Result<bool> {
    let v: serde_json::Value = serde_json::from_str(text).unwrap_or(serde_json::Value::Null);
    match v.get("type").and_then(|t| t.as_str()) {
        Some("session.created" | "transcription_session.created") => Ok(true),
        Some("error") => {
            let message = v
                .pointer("/error/message")
                .and_then(|m| m.as_str())
                .unwrap_or("the server reported an error")
                .to_owned();
            Err(ProctalError::Provider { status: 0, message })
        }
        _ => Ok(false),
    }
}

/// Builds the WebSocket upgrade request with the (sensitive-marked) auth header.
pub(crate) fn auth_request(url: &str, provider: ProviderKind, key: &str) -> Result<Request<()>> {
    let mut req = url
        .into_client_request()
        .map_err(|e| ProctalError::Network(e.to_string()))?;
    let (name, value) = auth_header(provider, key);
    let mut hv = HeaderValue::from_str(&value)
        .map_err(|_| ProctalError::Network("the API key contains invalid characters".into()))?;
    hv.set_sensitive(true);
    req.headers_mut().insert(name, hv);
    Ok(req)
}

pub(crate) type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// IPv4-first TCP connect, then TLS (wss) and the HTTP upgrade. Plain `ws://` is only
/// accepted in tests.
pub(crate) async fn open_socket(req: Request<()>, per_try: Duration) -> Result<WsStream> {
    #[cfg(not(test))]
    if req.uri().scheme_str() != Some("wss") {
        return Err(ProctalError::InvalidEndpoint(
            "realtime needs a wss address".into(),
        ));
    }
    let connector = Connector::Rustls(tls_config()?);
    let host = req
        .uri()
        .host()
        .ok_or_else(|| ProctalError::InvalidEndpoint("missing host".into()))?
        .to_owned();
    let port = req.uri().port_u16().unwrap_or(443);
    let tcp = crate::net::connect_tcp(&host, port, per_try).await?;
    let (ws, _resp) =
        tokio_tungstenite::client_async_tls_with_config(req, tcp, None, Some(connector))
            .await
            .map_err(map_ws_err)?;
    Ok(ws)
}

/// Returns milliseconds from connect start to the first `session.created` event.
pub async fn check_realtime(conn: &TranscriptionConnection) -> Result<u64> {
    let url = realtime_url(conn)?;
    let req = auth_request(&url, conn.provider, conn.key.expose())?;
    let started = Instant::now();
    let run = async {
        let mut ws = open_socket(req, Duration::from_secs(5)).await?;
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(t))) => {
                    if is_first_event(t.as_str())? {
                        let ms = started.elapsed().as_millis() as u64;
                        let _ = ws.close(None).await;
                        return Ok(ms);
                    }
                }
                Some(Ok(Message::Close(_))) | None => {
                    return Err(ProctalError::Network(
                        "the server closed the connection before sending a session event".into(),
                    ))
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(map_ws_err(e)),
            }
        }
    };
    match tokio::time::timeout(Duration::from_secs(15), run).await {
        Ok(r) => r,
        Err(_) => Err(ProctalError::Network("no response within 15 s".into())),
    }
}

pub(crate) fn map_ws_err(e: WsError) -> ProctalError {
    match e {
        WsError::Http(resp) => {
            let status = resp.status().as_u16();
            let body = resp
                .body()
                .as_ref()
                .map(|b| {
                    String::from_utf8_lossy(b)
                        .chars()
                        .take(200)
                        .collect::<String>()
                })
                .unwrap_or_default();
            let message = if body.trim().is_empty() {
                resp.status()
                    .canonical_reason()
                    .unwrap_or("request rejected")
                    .to_owned()
            } else {
                body
            };
            ProctalError::Provider { status, message }
        }
        other => ProctalError::Network(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Redacted;

    fn conn(provider: ProviderKind, ep: &str) -> TranscriptionConnection {
        TranscriptionConnection {
            provider,
            endpoint: crate::endpoint::validate_endpoint(ep).unwrap(),
            key: Redacted::new("k".into()),
            model: "m".into(),
        }
    }

    #[test]
    fn urls() {
        assert_eq!(
            realtime_url(&conn(
                ProviderKind::Azure,
                "https://a.services.ai.azure.com/openai/v1"
            ))
            .unwrap(),
            "wss://a.services.ai.azure.com/openai/v1/realtime?intent=transcription"
        );
        assert_eq!(
            realtime_url(&conn(ProviderKind::OpenAi, "https://api.openai.com/v1")).unwrap(),
            "wss://api.openai.com/v1/realtime?intent=transcription"
        );
    }

    #[test]
    fn first_event_detection() {
        assert!(is_first_event(r#"{"type":"session.created"}"#).unwrap());
        assert!(!is_first_event(r#"{"type":"other"}"#).unwrap());
        assert!(is_first_event(r#"{"type":"error","error":{"message":"bad"}}"#).is_err());
    }
}
