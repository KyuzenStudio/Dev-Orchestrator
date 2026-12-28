use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Endpoint {
    scheme: String,
    address: String,
}

impl Endpoint {
    pub const INVALID: &'static str = "Invalid endpoint. Use host:port with localhost, IPv4 or [IPv6], optionally prefixed by http://, https:// or tcp://. Port must be 1–65535.";

    pub fn parse(value: &str) -> Option<Self> {
        let (scheme, address) = value.split_once("://").unwrap_or(("http", value));
        let scheme = scheme.to_ascii_lowercase();
        if !matches!(scheme.as_str(), "http" | "https" | "tcp") {
            return None;
        }
        let (host, port) = address.trim_end_matches('/').rsplit_once(':')?;
        if !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let port = port.parse::<std::num::NonZeroU16>().ok()?;
        let host = if host.eq_ignore_ascii_case("localhost") {
            "localhost".into()
        } else if let Some(ip) = host.strip_prefix('[').and_then(|ip| ip.strip_suffix(']')) {
            let ip = ip.parse::<Ipv6Addr>().ok()?;
            if ip.is_unspecified() {
                "[::1]".into()
            } else {
                format!("[{ip}]")
            }
        } else {
            let ip = host.parse::<Ipv4Addr>().ok()?;
            if ip.is_unspecified() {
                Ipv4Addr::LOCALHOST
            } else {
                ip
            }
            .to_string()
        };
        Some(Self {
            scheme,
            address: format!("{host}:{port}"),
        })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn browser_url(&self) -> Option<String> {
        (self.scheme != "tcp").then(|| format!("{}://{}", self.scheme, self.address))
    }
}

impl TryFrom<String> for Endpoint {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or(Self::INVALID)
    }
}

impl From<Endpoint> for String {
    fn from(endpoint: Endpoint) -> Self {
        format!("{}://{}", endpoint.scheme, endpoint.address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_targets_are_origins_only() {
        for (input, url) in [
            ("0.0.0.0:3000", "http://127.0.0.1:3000"),
            ("https://localhost:7777/", "https://localhost:7777"),
            ("[::]:8080", "http://[::1]:8080"),
            ("192.168.1.2:5000", "http://192.168.1.2:5000"),
        ] {
            assert_eq!(
                Endpoint::parse(input).unwrap().browser_url().as_deref(),
                Some(url)
            );
        }
        let tunnel = Endpoint::parse("tcp://127.0.0.1:6379").unwrap();
        assert_eq!(tunnel.address(), "127.0.0.1:6379");
        assert!(tunnel.browser_url().is_none());
        for invalid in [
            "localhost:0",
            "localhost:65536",
            "http://user@localhost:80",
            "file://localhost:8000",
            "127.0.0.1:80/?token=secret",
            "localhost:80.evil",
            "localhost:80@127.0.0.1:80",
            "999.1.1.1:80",
        ] {
            assert!(Endpoint::parse(invalid).is_none(), "{invalid}");
        }
    }
}
