use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Bind address that can be either a TCP socket or Unix socket
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindAddr {
    Tcp(SocketAddr),
    Unix(PathBuf),
}

impl FromStr for BindAddr {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // First try to parse as SocketAddr
        if let Ok(socket_addr) = s.parse::<SocketAddr>() {
            return Ok(BindAddr::Tcp(socket_addr));
        }

        // If that fails, treat as a path
        Ok(BindAddr::Unix(PathBuf::from(s)))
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
        let addr: BindAddr = "127.0.0.1:8080".parse().unwrap();
        assert!(matches!(addr, BindAddr::Tcp(_)));
    }

    #[test]
    fn test_parse_unix() {
        let addr: BindAddr = "/tmp/socket".parse().unwrap();
        assert!(matches!(addr, BindAddr::Unix(_)));
    }

    #[test]
    fn test_display() {
        let tcp_addr: BindAddr = "127.0.0.1:8080".parse().unwrap();
        assert_eq!(tcp_addr.to_string(), "127.0.0.1:8080");

        let unix_addr: BindAddr = "/tmp/socket".parse().unwrap();
        assert_eq!(unix_addr.to_string(), "/tmp/socket");
    }
}
