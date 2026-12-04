//! Shared DNS resolution: IPv4 first. Some networks stall AAAA queries for seconds, and the
//! system resolver (getaddrinfo) waits for both families. hickory with `Ipv4thenIpv6` only
//! asks for AAAA when there is no A record, so IPv6-only hosts still resolve.

use std::net::{IpAddr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;

use hickory_resolver::config::LookupIpStrategy;
use hickory_resolver::TokioResolver;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use tokio::net::TcpStream;

use crate::{ProctalError, Result};

static RESOLVER: OnceLock<Option<TokioResolver>> = OnceLock::new();

fn resolver() -> Option<&'static TokioResolver> {
    RESOLVER
        .get_or_init(|| {
            let mut builder = TokioResolver::builder_tokio().ok()?;
            builder.options_mut().ip_strategy = LookupIpStrategy::Ipv4thenIpv6;
            builder.options_mut().timeout = Duration::from_secs(3);
            builder.build().ok()
        })
        .as_ref()
}

/// Stable sort putting IPv4 addresses before IPv6 and dropping duplicates.
pub fn order_ipv4_first(mut addrs: Vec<IpAddr>) -> Vec<IpAddr> {
    let mut seen = Vec::with_capacity(addrs.len());
    addrs.retain(|a| {
        if seen.contains(a) {
            false
        } else {
            seen.push(*a);
            true
        }
    });
    addrs.sort_by_key(|a| a.is_ipv6());
    addrs
}

/// Resolves `host` to IP addresses, IPv4 first. Uses hickory with the system DNS config and
/// falls back to the OS resolver if hickory is unavailable or fails.
pub async fn resolve_host(host: &str) -> Result<Vec<IpAddr>> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![ip]);
    }
    if let Some(r) = resolver() {
        if let Ok(lookup) = r.lookup_ip(host).await {
            let v = order_ipv4_first(lookup.iter().collect());
            if !v.is_empty() {
                return Ok(v);
            }
        }
    }
    let found = tokio::net::lookup_host((host, 0))
        .await
        .map_err(|e| ProctalError::Network(format!("could not resolve {host}: {e}")))?;
    let v = order_ipv4_first(found.map(|s| s.ip()).collect());
    if v.is_empty() {
        return Err(ProctalError::Network(format!("could not resolve {host}")));
    }
    Ok(v)
}

/// reqwest resolver backed by `resolve_host`.
#[derive(Debug, Default, Clone, Copy)]
pub struct Ipv4FirstResolver;

impl Resolve for Ipv4FirstResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let ips = resolve_host(name.as_str())
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
            let addrs: Addrs = Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(addrs)
        })
    }
}

/// Connects to `host:port`, trying each resolved address in order (IPv4 first) with a
/// per-address timeout.
pub async fn connect_tcp(host: &str, port: u16, per_try: Duration) -> Result<TcpStream> {
    let ips = resolve_host(host).await?;
    let mut last = format!("could not connect to {host}");
    for ip in ips {
        match tokio::time::timeout(per_try, TcpStream::connect(SocketAddr::new(ip, port))).await {
            Ok(Ok(s)) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Ok(Err(e)) => last = format!("could not connect to {host}: {e}"),
            Err(_) => last = format!("connecting to {host} timed out"),
        }
    }
    Err(ProctalError::Network(last))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv4_first_and_dedup() {
        let v6: IpAddr = "2001:db8::1".parse().unwrap();
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        assert_eq!(order_ipv4_first(vec![v6, a, v6, b]), vec![a, b, v6]);
        assert_eq!(order_ipv4_first(vec![v6]), vec![v6]);
        assert!(order_ipv4_first(vec![]).is_empty());
    }

    #[tokio::test]
    async fn literal_ip_skips_dns() {
        let ips = resolve_host("127.0.0.1").await.unwrap();
        assert_eq!(ips, vec!["127.0.0.1".parse::<IpAddr>().unwrap()]);
    }
}
