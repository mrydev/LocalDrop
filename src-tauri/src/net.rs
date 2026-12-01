//! Network interface enumeration and helpers (Windows).

use crate::views::InterfaceView;
use std::net::{IpAddr, Ipv4Addr};

/// Lists local network interfaces with IPv4 addresses, netmasks and broadcast addresses.
pub fn interfaces() -> Vec<InterfaceView> {
    let mut out = Vec::new();
    if let Ok(adapters) = ipconfig::get_adapters() {
        for adapter in adapters {
            // prefixes(): (address, prefix length) pairs from the OS.
            let masks: Vec<(Ipv4Addr, u32)> = adapter
                .prefixes()
                .iter()
                .filter_map(|(ip, p)| match ip {
                    IpAddr::V4(v) => Some((*v, *p)),
                    _ => None,
                })
                .collect();
            for ip in adapter.ip_addresses() {
                if let IpAddr::V4(v4) = ip {
                    if v4.is_loopback() {
                        continue;
                    }
                    let name = adapter.friendly_name().to_string();
                    // Find a prefix entry matching this address.
                    let prefix = masks
                        .iter()
                        .find(|(m, _)| *m == *v4)
                        .map(|(_, p)| *p)
                        .unwrap_or(0);
                    let (netmask, broadcast) = if prefix > 0 && prefix <= 32 {
                        let mask_u32 = if prefix == 32 {
                            u32::MAX
                        } else {
                            !(u32::MAX >> prefix)
                        };
                        let mask = Ipv4Addr::from(mask_u32);
                        let b = Ipv4Addr::from(u32::from(*v4) | !mask_u32);
                        (mask.to_string(), b.to_string())
                    } else {
                        ("0.0.0.0".to_string(), "0.0.0.0".to_string())
                    };
                    out.push(InterfaceView {
                        name,
                        ip: v4.to_string(),
                        netmask,
                        broadcast,
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Our best-guess local IPv4 addresses (non-loopback).
pub fn local_ipv4s() -> Vec<Ipv4Addr> {
    interfaces()
        .into_iter()
        .filter_map(|i| i.ip.parse::<Ipv4Addr>().ok())
        .collect()
}

/// Parses "host", "host:port" or an IPv4 literal. Returns (host, port).
pub fn parse_host_port(s: &str, default_port: u16) -> (String, u16) {
    let s = s.trim();
    if let Ok(ip) = s.parse::<IpAddr>() {
        return (ip.to_string(), default_port);
    }
    // IPv6 with brackets
    if s.starts_with('[') {
        if let Some(idx) = s.find(']') {
            let host = s[1..idx].to_string();
            let port = s[idx + 1..]
                .strip_prefix(':')
                .and_then(|p| p.parse().ok())
                .unwrap_or(default_port);
            return (host, port);
        }
    }
    if let Some((host, port)) = s.rsplit_once(':') {
        if !host.is_empty() && !host.contains("::") {
            if let Ok(p) = port.parse::<u16>() {
                return (host.to_string(), p);
            }
        }
    }
    (s.to_string(), default_port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_port_parsing() {
        assert_eq!(parse_host_port("192.168.1.5", 53310), ("192.168.1.5".into(), 53310));
        assert_eq!(parse_host_port("192.168.1.5:9000", 53310), ("192.168.1.5".into(), 9000));
        assert_eq!(parse_host_port("mypc", 53310), ("mypc".into(), 53310));
        assert_eq!(parse_host_port("mypc:1234", 53310), ("mypc".into(), 1234));
        assert_eq!(parse_host_port("[::1]:8080", 53310), ("::1".into(), 8080));
    }

    #[test]
    fn lists_interfaces() {
        let ifaces = interfaces();
        for i in &ifaces {
            assert!(!i.ip.is_empty());
            assert!(i.ip.parse::<Ipv4Addr>().is_ok());
        }
    }
}
