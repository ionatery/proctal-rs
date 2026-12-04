//! Endpoint allow-list (PLAN section 6): https only, and only Azure OpenAI / Azure AI
//! Foundry / api.openai.com hosts. The API key is only ever sent to a URL that passed
//! this check.

use url::Url;

use crate::ProctalError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EndpointError {
    #[error("the endpoint isn't a valid URL")]
    Invalid,
    #[error("the endpoint must start with https://")]
    NotHttps,
    #[error("the endpoint must not contain a username, password or custom port")]
    Credentials,
    #[error(
        "only *.openai.azure.com, *.services.ai.azure.com and api.openai.com endpoints are allowed"
    )]
    HostNotAllowed,
}

impl From<EndpointError> for ProctalError {
    fn from(e: EndpointError) -> Self {
        ProctalError::InvalidEndpoint(e.to_string())
    }
}

fn host_allowed(host: &str) -> bool {
    fn subdomain_of(host: &str, suffix: &str) -> bool {
        host.strip_suffix(suffix)
            .is_some_and(|label| !label.is_empty())
    }
    host == "api.openai.com"
        || subdomain_of(host, ".openai.azure.com")
        || subdomain_of(host, ".services.ai.azure.com")
}

/// Validates and normalises: lower-case host, no query/fragment, no trailing slash.
pub fn validate_endpoint(input: &str) -> Result<Url, EndpointError> {
    let mut url = Url::parse(input.trim()).map_err(|_| EndpointError::Invalid)?;
    if url.scheme() != "https" {
        return Err(EndpointError::NotHttps);
    }
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return Err(EndpointError::Credentials);
    }
    // `Url` lower-cases and IDNA-normalises the host; IP literals have no domain form.
    let host = match url.host() {
        Some(url::Host::Domain(d)) => d.trim_end_matches('.').to_owned(),
        _ => return Err(EndpointError::HostNotAllowed),
    };
    if !host_allowed(&host) {
        return Err(EndpointError::HostNotAllowed);
    }
    url.set_query(None);
    url.set_fragment(None);
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> String {
        validate_endpoint(s).unwrap().to_string()
    }

    #[test]
    fn accepts_allowed_hosts() {
        assert_eq!(
            ok("https://my-res.openai.azure.com"),
            "https://my-res.openai.azure.com/"
        );
        assert_eq!(
            ok("https://api.openai.com/v1/"),
            "https://api.openai.com/v1"
        );
        assert_eq!(
            ok("https://x.services.ai.azure.com/openai/v1"),
            "https://x.services.ai.azure.com/openai/v1"
        );
        assert_eq!(
            ok("  HTTPS://My-Res.OpenAI.Azure.com/  "),
            "https://my-res.openai.azure.com/"
        );
    }

    #[test]
    fn strips_query_and_fragment() {
        assert_eq!(
            ok("https://a.openai.azure.com/openai/v1?api-version=x#f"),
            "https://a.openai.azure.com/openai/v1"
        );
    }

    #[test]
    fn rejects_http_and_other_schemes() {
        assert_eq!(
            validate_endpoint("http://a.openai.azure.com"),
            Err(EndpointError::NotHttps)
        );
        assert_eq!(
            validate_endpoint("wss://a.openai.azure.com"),
            Err(EndpointError::NotHttps)
        );
        assert_eq!(
            validate_endpoint("ftp://api.openai.com"),
            Err(EndpointError::NotHttps)
        );
    }

    #[test]
    fn rejects_lookalike_hosts() {
        for bad in [
            "https://evil.com",
            "https://openai.azure.com",
            "https://.openai.azure.com",
            "https://evilopenai.azure.com.evil.com",
            "https://evil.com/.openai.azure.com",
            "https://api.openai.com.evil.com",
            "https://xapi.openai.com",
            "https://a.openai.azure.com.attacker.io",
            "https://127.0.0.1",
            "https://[::1]",
            "https://localhost",
        ] {
            assert!(validate_endpoint(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_userinfo_and_ports() {
        assert_eq!(
            validate_endpoint("https://api.openai.com@evil.com"),
            Err(EndpointError::Credentials)
        );
        assert_eq!(
            validate_endpoint("https://user:pw@api.openai.com"),
            Err(EndpointError::Credentials)
        );
        assert_eq!(
            validate_endpoint("https://api.openai.com:8443"),
            Err(EndpointError::Credentials)
        );
        // The default port is dropped by the URL parser, so it is accepted.
        assert_eq!(ok("https://api.openai.com:443"), "https://api.openai.com/");
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(validate_endpoint(""), Err(EndpointError::Invalid));
        assert_eq!(validate_endpoint("not a url"), Err(EndpointError::Invalid));
    }
}
