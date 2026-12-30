use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Bind address that can be either a TCP socket or Unix socket.
///
/// Text input accepts a numeric socket address or a Unix path containing `/`.
/// Use `./ui.sock` for a socket in the current directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindAddr {
    Tcp(SocketAddr),
    Unix(PathBuf),
}

impl FromStr for BindAddr {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Ok(socket_addr) = s.parse::<SocketAddr>() {
            return Ok(BindAddr::Tcp(socket_addr));
        }

        if s.contains('/') {
            return Ok(BindAddr::Unix(PathBuf::from(s)));
        }

        Err("expected numeric IP:PORT or [IPv6]:PORT, or a Unix socket path containing '/' (e.g. ./ui.sock)".into())
    }
}

impl std::fmt::Display for BindAddr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindAddr::Tcp(addr) => write!(f, "{}", addr),
            BindAddr::Unix(path) => write!(f, "{}", path.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_tcp() {
        for input in ["127.0.0.1:8080", "[::1]:6910"] {
            assert_eq!(
                input.parse::<BindAddr>().unwrap(),
                BindAddr::Tcp(input.parse().unwrap())
            );
        }
    }

    #[test]
    fn test_parse_unix() {
        for input in ["/tmp/socket", "tmp/ui.sock", "./127.0.0.1:65536"] {
            assert_eq!(
                input.parse::<BindAddr>().unwrap(),
                BindAddr::Unix(PathBuf::from(input))
            );
        }
    }

    #[test]
    fn test_parse_invalid() {
        for input in [
            "127.0.0.1:65536",
            "127.0.0.1:http",
            "::1:6910",
            "127.0.0.1",
            "::1",
            "6910",
            "localhost",
            "localhost:6910",
            "ui.sock",
            "",
        ] {
            assert!(input.parse::<BindAddr>().is_err(), "{input:?}");
        }
    }

    #[test]
    fn test_display() {
        let tcp_addr: BindAddr = "127.0.0.1:8080".parse().unwrap();
        assert_eq!(tcp_addr.to_string(), "127.0.0.1:8080");

        let unix_addr: BindAddr = "/tmp/socket".parse().unwrap();
        assert_eq!(unix_addr.to_string(), "/tmp/socket");
    }
}
