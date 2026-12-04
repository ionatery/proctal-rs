//! Connection check for realtime transcription: opens the realtime WebSocket, waits for the
//! HTTP 101 upgrade and the first server event, then closes. M1's realtime client reuses
//! `realtime_url` and `install_crypto_provider`.

use std::sync::Once;
use std::time::{Duration, Instant};

use futures::StreamExt;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::providers::TranscriptionConnection;
use crate::{ProctalError, ProviderKind, Result};

static CRYPTO: Once = Once::new();

/// Installs the process-wide rustls crypto provider (idempotent).
pub fn install_crypto_provider() {
    CRYPTO.call_once(|| {
        // Err means another provider was already installed, which is fine.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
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

/// Returns milliseconds from connect start to the first `session.created` event.
pub async fn check_realtime(conn: &TranscriptionConnection) -> Result<u64> {
    install_crypto_provider();
    let url = realtime_url(conn)?;
    let mut req = url.into_client_request().map_err(|e| ProctalError::Network(e.to_string()))?;
    let key = conn.key.expose();
    let (name, value) = match conn.provider {
        ProviderKind::Azure => ("api-key", key.clone()),
        ProviderKind::OpenAi => ("authorization", format!("Bearer {key}")),
    };
    let mut hv = HeaderValue::from_str(&value)
        .map_err(|_| ProctalError::Network("the API key contains invalid characters".into()))?;
    hv.set_sensitive(true);
    req.headers_mut().insert(name, hv);

    let started = Instant::now();
    let run = async {
        let host = conn
            .endpoint
            .host_str()
            .ok_or_else(|| ProctalError::InvalidEndpoint("missing host".into()))?;
        let tcp = crate::net::connect_tcp(host, 443, Duration::from_secs(5)).await?;
        let (mut ws, _resp) = tokio_tungstenite::client_async_tls_with_config(req, tcp, None, None)
            .await
            .map_err(map_ws_err)?;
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

fn map_ws_err(e: WsError) -> ProctalError {
    match e {
        WsError::Http(resp) => {
            let status = resp.status().as_u16();
            let body = resp
                .body()
                .as_ref()
                .map(|b| String::from_utf8_lossy(b).chars().take(200).collect::<String>())
                .unwrap_or_default();
            let message = if body.trim().is_empty() {
                resp.status().canonical_reason().unwrap_or("request rejected").to_owned()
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
            realtime_url(&conn(ProviderKind::Azure, "https://a.services.ai.azure.com/openai/v1")).unwrap(),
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
