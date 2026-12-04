//! Provider implementations behind the `AnswerProvider` / `TranscriptionProvider` traits.

pub mod realtime;
pub mod responses;
pub mod vad;
pub mod ws;

/// Old module path, kept until src-tauri switches to `providers::ws`.
pub use ws as realtime_check;

use std::sync::Arc;
use std::time::Duration;

use crate::endpoint::validate_endpoint;
use crate::{
    AnswerEvent, AnswerProvider, AnswerRequest, AppPreferences, ChatMessage, ProctalError,
    ProviderFactory, ProviderKind, Redacted, Result, Role, SecretStore, TranscriptionProvider,
};
use futures::StreamExt;
use tokio_util::sync::CancellationToken;
use url::Url;

pub use realtime::RealtimeTranscription;
pub use responses::ResponsesProvider;

/// Keychain account holding the API key.
pub const API_KEY_ACCOUNT: &str = "api-key";

/// Keychain account holding the separate transcription API key.
pub const TRANSCRIBE_KEY_ACCOUNT: &str = "transcribe-api-key";

/// Resolved, validated connection for realtime transcription.
#[derive(Debug)]
pub struct TranscriptionConnection {
    pub provider: ProviderKind,
    pub endpoint: Url,
    pub key: Redacted<String>,
    pub model: String,
}

/// Reads and trims the API key stored under `account`; missing or blank is `NotConfigured`.
fn read_key(secrets: &dyn SecretStore, account: &str) -> Result<Redacted<String>> {
    match secrets.get(account)? {
        Some(k) if !k.trim().is_empty() => Ok(Redacted::new(k.trim().to_owned())),
        _ => Err(ProctalError::NotConfigured),
    }
}

/// Header name and value carrying the API key for `provider` (Azure `api-key`, OpenAI bearer).
pub(crate) fn auth_header(provider: ProviderKind, key: &str) -> (&'static str, String) {
    match provider {
        ProviderKind::Azure => ("api-key", key.to_owned()),
        ProviderKind::OpenAi => ("authorization", format!("Bearer {key}")),
    }
}

/// Shared: the answer provider/endpoint and `api-key`. Not shared: the `transcribe_*`
/// settings and `transcribe-api-key`. Anything empty is `NotConfigured`.
pub fn transcription_connection(
    secrets: &dyn SecretStore,
    prefs: &AppPreferences,
) -> Result<TranscriptionConnection> {
    let (provider, endpoint, account) = if prefs.transcribe_shared {
        (prefs.provider, prefs.endpoint.as_str(), API_KEY_ACCOUNT)
    } else {
        (
            prefs.transcribe_provider,
            prefs.transcribe_endpoint.as_str(),
            TRANSCRIBE_KEY_ACCOUNT,
        )
    };
    let model = prefs.transcribe_model.trim();
    if endpoint.trim().is_empty() || model.is_empty() {
        return Err(ProctalError::NotConfigured);
    }
    let endpoint = validate_endpoint(endpoint)?;
    let key = read_key(secrets, account)?;
    Ok(TranscriptionConnection {
        provider,
        endpoint,
        key,
        model: model.to_owned(),
    })
}

/// Builds the shared HTTP client for providers that carry credentials: https only,
/// redirects disabled (a redirect would forward the key to another host), timeouts set.
pub fn secure_http_client() -> Result<reqwest::Client> {
    ws::install_crypto_provider();
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .dns_resolver(Arc::new(crate::net::Ipv4FirstResolver))
        .connect_timeout(Duration::from_secs(10))
        // Idle timeout between body chunks; reasoning models may think for a while.
        .read_timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| ProctalError::Network(e.to_string()))
}

/// Real `ProviderFactory`: reads the key from the `SecretStore` on every call, so key and
/// endpoint changes apply to the next session.
pub struct DefaultProviderFactory {
    secrets: Arc<dyn SecretStore>,
    client: reqwest::Client,
}

impl DefaultProviderFactory {
    pub fn new(secrets: Arc<dyn SecretStore>) -> Result<Self> {
        Ok(Self {
            secrets,
            client: secure_http_client()?,
        })
    }
}

impl ProviderFactory for DefaultProviderFactory {
    fn answer(&self, prefs: &AppPreferences) -> Result<Arc<dyn AnswerProvider>> {
        if prefs.endpoint.trim().is_empty() {
            return Err(ProctalError::NotConfigured);
        }
        let endpoint = validate_endpoint(&prefs.endpoint)?;
        let key = read_key(self.secrets.as_ref(), API_KEY_ACCOUNT)?;
        Ok(Arc::new(ResponsesProvider::new(
            self.client.clone(),
            prefs.provider,
            &endpoint,
            key,
        )))
    }

    fn transcription(&self, prefs: &AppPreferences) -> Result<Arc<dyn TranscriptionProvider>> {
        let conn = transcription_connection(self.secrets.as_ref(), prefs)?;
        Ok(Arc::new(RealtimeTranscription::new(
            &conn,
            &prefs.language,
            prefs.spoken_math,
        )?))
    }
}

/// Sends a tiny request with the answer model and waits for the first event.
/// Returns the time to first token in milliseconds. Used by "Test connection".
pub async fn check_connection(
    factory: &dyn ProviderFactory,
    prefs: &AppPreferences,
) -> Result<u64> {
    let model = prefs.answer_model.trim();
    if model.is_empty() {
        return Err(ProctalError::NotConfigured);
    }
    let provider = factory.answer(prefs)?;
    let req = AnswerRequest {
        model: model.to_owned(),
        reasoning: prefs.reasoning,
        instructions: "Reply with the single word OK.".into(),
        messages: vec![ChatMessage {
            role: Role::User,
            text: "ping".into(),
        }],
        images: Vec::new(),
        json_schema: None,
    };
    let cancel = CancellationToken::new();
    let started = std::time::Instant::now();
    let mut stream = provider.stream(req, cancel.clone());
    let first = tokio::time::timeout(Duration::from_secs(20), stream.next()).await;
    cancel.cancel();
    match first {
        Err(_) => Err(ProctalError::Network("no response within 20 s".into())),
        Ok(None) => Err(ProctalError::Network(
            "the response ended without any text".into(),
        )),
        Ok(Some(Err(e))) => Err(e),
        Ok(Some(Ok(AnswerEvent::Delta(_) | AnswerEvent::Done { .. }))) => {
            Ok(started.elapsed().as_millis() as u64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MemSecrets(Mutex<Option<String>>);
    impl SecretStore for MemSecrets {
        fn get(&self, account: &str) -> Result<Option<String>> {
            assert_eq!(account, "api-key");
            Ok(self.0.lock().unwrap().clone())
        }
        fn set(&self, _: &str, v: Option<&str>) -> Result<()> {
            *self.0.lock().unwrap() = v.map(Into::into);
            Ok(())
        }
    }

    fn prefs(endpoint: &str) -> AppPreferences {
        AppPreferences {
            endpoint: endpoint.into(),
            ..Default::default()
        }
    }

    #[test]
    fn factory_requires_endpoint_and_key() {
        let secrets = Arc::new(MemSecrets::default());
        let f = DefaultProviderFactory::new(secrets.clone()).unwrap();
        assert_eq!(
            f.answer(&prefs("")).err(),
            Some(ProctalError::NotConfigured)
        );
        assert_eq!(
            f.answer(&prefs("https://a.openai.azure.com")).err(),
            Some(ProctalError::NotConfigured)
        );
        secrets.set("api-key", Some("k")).unwrap();
        assert!(f.answer(&prefs("https://a.openai.azure.com")).is_ok());
        // Key changes apply without rebuilding the factory.
        secrets.set("api-key", None).unwrap();
        assert!(f.answer(&prefs("https://a.openai.azure.com")).is_err());
    }

    #[test]
    fn factory_rejects_disallowed_endpoint_even_with_key() {
        let secrets = Arc::new(MemSecrets::default());
        secrets.set("api-key", Some("k")).unwrap();
        let f = DefaultProviderFactory::new(secrets).unwrap();
        assert!(matches!(
            f.answer(&prefs("https://evil.com")),
            Err(ProctalError::InvalidEndpoint(_))
        ));
        assert!(matches!(
            f.answer(&prefs("http://a.openai.azure.com")),
            Err(ProctalError::InvalidEndpoint(_))
        ));
    }

    #[derive(Default)]
    struct MapSecrets(Mutex<std::collections::HashMap<String, String>>);
    impl SecretStore for MapSecrets {
        fn get(&self, account: &str) -> Result<Option<String>> {
            Ok(self.0.lock().unwrap().get(account).cloned())
        }
        fn set(&self, account: &str, v: Option<&str>) -> Result<()> {
            let mut m = self.0.lock().unwrap();
            match v {
                Some(v) => m.insert(account.into(), v.into()),
                None => m.remove(account),
            };
            Ok(())
        }
    }

    fn tprefs(shared: bool) -> AppPreferences {
        AppPreferences {
            endpoint: "https://ans.openai.azure.com".into(),
            provider: ProviderKind::Azure,
            transcribe_shared: shared,
            transcribe_provider: ProviderKind::OpenAi,
            transcribe_endpoint: "https://api.openai.com/v1".into(),
            transcribe_model: "gpt-live".into(),
            ..Default::default()
        }
    }

    #[test]
    fn transcription_connection_shared_uses_answer_settings() {
        let s = MapSecrets::default();
        assert_eq!(
            transcription_connection(&s, &tprefs(true)).err(),
            Some(ProctalError::NotConfigured)
        );
        s.set("transcribe-api-key", Some("other")).unwrap();
        assert!(transcription_connection(&s, &tprefs(true)).is_err());
        s.set("api-key", Some(" answer ")).unwrap();
        let c = transcription_connection(&s, &tprefs(true)).unwrap();
        assert_eq!(c.provider, ProviderKind::Azure);
        assert_eq!(c.endpoint.host_str(), Some("ans.openai.azure.com"));
        assert_eq!(c.key.expose(), "answer");
        assert_eq!(c.model, "gpt-live");
    }

    #[test]
    fn transcription_connection_separate_uses_own_settings() {
        let s = MapSecrets::default();
        s.set("api-key", Some("answer")).unwrap();
        assert_eq!(
            transcription_connection(&s, &tprefs(false)).err(),
            Some(ProctalError::NotConfigured)
        );
        s.set("transcribe-api-key", Some("own")).unwrap();
        let c = transcription_connection(&s, &tprefs(false)).unwrap();
        assert_eq!(c.provider, ProviderKind::OpenAi);
        assert_eq!(c.endpoint.host_str(), Some("api.openai.com"));
        assert_eq!(c.key.expose(), "own");
    }

    #[test]
    fn transcription_connection_requires_endpoint_and_model() {
        let s = MapSecrets::default();
        s.set("api-key", Some("k")).unwrap();
        let mut p = tprefs(true);
        p.transcribe_model = " ".into();
        assert_eq!(
            transcription_connection(&s, &p).err(),
            Some(ProctalError::NotConfigured)
        );
        let mut p = tprefs(true);
        p.endpoint.clear();
        assert_eq!(
            transcription_connection(&s, &p).err(),
            Some(ProctalError::NotConfigured)
        );
        let mut p = tprefs(true);
        p.endpoint = "https://evil.com".into();
        assert!(matches!(
            transcription_connection(&s, &p),
            Err(ProctalError::InvalidEndpoint(_))
        ));
    }

    #[test]
    fn transcription_factory_requires_configuration() {
        let f = DefaultProviderFactory::new(Arc::new(MemSecrets::default())).unwrap();
        assert!(matches!(
            f.transcription(&prefs("")),
            Err(ProctalError::NotConfigured)
        ));
    }

    #[test]
    fn transcription_factory_builds_with_key() {
        let s = Arc::new(MapSecrets::default());
        s.set("api-key", Some("k")).unwrap();
        let f = DefaultProviderFactory::new(s).unwrap();
        assert!(f.transcription(&tprefs(true)).is_ok());
    }
}
