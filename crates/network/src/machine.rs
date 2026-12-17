//! Leitura do que cada programa do sistema informa sobre a máquina.

use std::net::Ipv4Addr;

use ipnet::Ipv4Net;

use crate::{Iface, Proto};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener {
    pub protocol: Proto,
    pub port: u16,
    /// `None` para portas do próprio sistema, como a do WireGuard.
    pub program: Option<String>,
}

/// Lê `ss -Htulnp`, sem as portas que só atendem a própria máquina.
pub fn listeners(text: &str) -> Vec<Listener> {
    let mut found: Vec<Listener> = Vec::new();
    for line in text.lines() {
        let words: Vec<_> = line.split_whitespace().collect();
        let protocol = match words.first() {
            Some(&"tcp") => Proto::Tcp,
            Some(&"udp") => Proto::Udp,
            _ => continue,
        };
        let Some((address, port)) = words.get(4).and_then(|local| local.rsplit_once(':')) else { continue };
        let Ok(port) = port.parse() else { continue };
        if address.starts_with("127.") || address == "[::1]" || address.ends_with("%lo") {
            continue;
        }
        let program =
            line.split_once("((\"").and_then(|(_, rest)| rest.split_once('"')).map(|(name, _)| name.to_owned());
        let listener = Listener { protocol, port, program };
        if !found.contains(&listener) {
            found.push(listener);
        }
    }
    found
}

/// Lê `ip -4 -o addr`.
pub fn addresses(text: &str) -> Vec<(Iface, Ipv4Net)> {
    let address = |line: &str| {
        let mut words = line.split_whitespace().skip(1);
        let iface = Iface::try_from(words.next()?.to_owned()).ok()?;
        Some((iface, words.nth(1)?.parse().ok()?))
    };
    text.lines().filter_map(address).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub via: Option<Ipv4Addr>,
    pub iface: Iface,
}

/// Lê `ip -4 route show default`. Vale a primeira rota.
pub fn default_route(text: &str) -> Option<Route> {
    let words: Vec<_> = text.lines().next()?.split_whitespace().collect();
    let after = |flag: &str| words.iter().position(|w| *w == flag).and_then(|i| words.get(i + 1));
    let iface = Iface::try_from((*after("dev")?).to_owned()).ok()?;
    Some(Route { via: after("via").and_then(|ip| ip.parse().ok()), iface })
}
