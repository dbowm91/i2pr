use core::net::{IpAddr, SocketAddr};

use crate::ClientError;

/// Transport requirements only; no TLS verification has taken place.
/// A future HTTPS adapter must validate a separately supplied explicit trust
/// anchor and the exact TLS identity, rather than consult native roots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecurityIntent {
    HttpsExplicitCa,
    /// Explicit local Java API compatibility, never automatic fallback.
    HttpLoopback,
}

/// One fixed physical endpoint and logical TLS identity. Not a URL parser:
/// userinfo, query, fragment, resolver, proxy and redirects are not supported.
#[derive(Clone, Eq, PartialEq)]
pub struct EndpointIntent {
    address: SocketAddr,
    tls_name: Option<String>,
    path: String,
    security: SecurityIntent,
}

impl EndpointIntent {
    pub fn https_explicit_ca(
        ip: &str,
        port: u16,
        tls_name: &str,
        path: &str,
    ) -> Result<Self, ClientError> {
        if !valid_tls_name(tls_name) {
            return Err(ClientError::InvalidEndpoint);
        }
        Self::new(
            ip,
            port,
            Some(tls_name.to_owned()),
            path,
            SecurityIntent::HttpsExplicitCa,
        )
    }

    pub fn http_loopback(ip: &str, port: u16, path: &str) -> Result<Self, ClientError> {
        Self::new(ip, port, None, path, SecurityIntent::HttpLoopback)
    }

    fn new(
        ip: &str,
        port: u16,
        tls_name: Option<String>,
        path: &str,
        security: SecurityIntent,
    ) -> Result<Self, ClientError> {
        if ip.len() > 45 || port == 0 || !valid_path(path) {
            return Err(ClientError::InvalidEndpoint);
        }
        let ip: IpAddr = ip.parse().map_err(|_| ClientError::InvalidEndpoint)?;
        if ip.is_unspecified()
            || ip.is_multicast()
            || (security == SecurityIntent::HttpLoopback && !ip.is_loopback())
        {
            return Err(ClientError::InvalidEndpoint);
        }
        Ok(Self {
            address: SocketAddr::new(ip, port),
            tls_name,
            path: path.to_owned(),
            security,
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }
    pub fn tls_name(&self) -> Option<&str> {
        self.tls_name.as_deref()
    }
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn security(&self) -> SecurityIntent {
        self.security
    }
}

fn valid_path(path: &str) -> bool {
    (1..=128).contains(&path.len())
        && path.starts_with('/')
        && !path.contains("//")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-'))
}

fn valid_tls_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 253 {
        return false;
    }
    if name.parse::<IpAddr>().is_ok() {
        return true;
    }
    name.split('.').all(|label| {
        (1..=63).contains(&label.len())
            && label.as_bytes()[0].is_ascii_alphanumeric()
            && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_endpoint_and_local_plaintext_only() {
        let p =
            EndpointIntent::https_explicit_ca("192.0.2.1", 7650, "router.example", "/").unwrap();
        assert_eq!(p.address().port(), 7650);
        assert_eq!(p.tls_name(), Some("router.example"));
        assert_eq!(p.security(), SecurityIntent::HttpsExplicitCa);
        for ip in ["127.0.0.1", "::1"] {
            let p = EndpointIntent::http_loopback(ip, 7657, "/jsonrpc/").unwrap();
            assert_eq!(p.security(), SecurityIntent::HttpLoopback);
            assert!(p.tls_name().is_none());
        }
        for ip in [
            "localhost",
            "192.0.2.1",
            "::ffff:127.0.0.1",
            "0.0.0.0",
            "224.0.0.1",
        ] {
            assert!(EndpointIntent::http_loopback(ip, 7657, "/jsonrpc/").is_err());
        }
        for name in [
            "",
            "https://router.example",
            "router.example:7650",
            "test.",
            "bad_.test",
            "a\r\nb",
        ] {
            assert!(EndpointIntent::https_explicit_ca("127.0.0.1", 7650, name, "/").is_err());
        }
        for path in ["", "//other", "/../", "/a?x=1", "/a#x", "/%2f", "/\r\n"] {
            assert!(EndpointIntent::http_loopback("127.0.0.1", 7657, path).is_err());
        }
    }
}
