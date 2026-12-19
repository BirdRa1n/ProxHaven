//! Interfaces de rede, lidas com o `ip` do próprio servidor, também para os containers.

use protocol::tools::Interface;
use serde::Deserialize;

#[derive(Deserialize)]
struct Link {
    ifname: String,
    #[serde(default)]
    flags: Vec<String>,
    address: Option<String>,
    #[serde(default)]
    addr_info: Vec<Address>,
    stats64: Option<Stats>,
}

#[derive(Deserialize)]
struct Address {
    local: Option<String>,
    prefixlen: Option<u8>,
    #[serde(default)]
    scope: String,
}

#[derive(Deserialize)]
struct Stats {
    rx: Counter,
    tx: Counter,
}

#[derive(Deserialize)]
struct Counter {
    bytes: u64,
}

/// Saída de `ip -j -s address show`. O endereço local de IPv6 existe sempre e não diz nada.
pub fn interfaces(json: &str) -> Vec<Interface> {
    let links: Vec<Link> = serde_json::from_str(json).unwrap_or_default();
    let row = |l: Link| Interface {
        up: l.flags.iter().any(|f| f == "LOWER_UP"),
        mac: l.address,
        addresses: l
            .addr_info
            .into_iter()
            .filter(|a| a.scope != "link")
            .filter_map(|a| Some(format!("{}/{}", a.local?, a.prefixlen?)))
            .collect(),
        received: l.stats64.as_ref().map_or(0, |s| s.rx.bytes),
        sent: l.stats64.as_ref().map_or(0, |s| s.tx.bytes),
        name: l.ifname,
    };
    links.into_iter().filter(|l| l.ifname != "lo").map(row).collect()
}

/// Interface da saída para a internet, de `ip -j route show default`.
pub fn main_interface(json: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Route {
        dev: String,
    }
    serde_json::from_str::<Vec<Route>>(json).ok()?.into_iter().next().map(|r| r.dev)
}

/// Há placa de rede de máquina virtual ou container entre as portas, de `ip -j link show master`.
pub fn has_guests(json: &str) -> bool {
    #[derive(Deserialize)]
    struct Port {
        ifname: String,
    }
    let ports: Vec<Port> = serde_json::from_str(json).unwrap_or_default();
    ports.iter().any(|p| ["veth", "tap", "fwpr"].iter().any(|kind| p.ifname.starts_with(kind)))
}
