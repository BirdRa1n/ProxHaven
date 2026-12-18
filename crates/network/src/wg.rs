//! Chaves, endereços e arquivos do WireGuard.

use std::fmt;
use std::net::Ipv4Addr;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use ipnet::Ipv4Net;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::{Name, WgKey};

#[derive(Clone)]
pub struct PrivateKey(StaticSecret);

impl PrivateKey {
    pub fn random() -> Self {
        Self(StaticSecret::from(rand::random::<[u8; 32]>()))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let bytes = Zeroizing::new(BASE64_STANDARD.decode(text).ok()?);
        Some(Self(StaticSecret::from(<[u8; 32]>::try_from(bytes.as_slice()).ok()?)))
    }

    pub fn public(&self) -> WgKey {
        let text = BASE64_STANDARD.encode(PublicKey::from(&self.0).as_bytes());
        WgKey::try_from(text).expect("32 bytes em base64 são sempre uma chave válida")
    }

    pub fn expose(&self) -> Zeroizing<String> {
        Zeroizing::new(BASE64_STANDARD.encode(self.0.as_bytes()))
    }
}

impl fmt::Debug for PrivateKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Próximo endereço livre na rede do servidor. `used` deve incluir os participantes vistos na VPS:
/// repetir um endereço tira o acesso de quem já o usa.
pub fn free_address(used: &[Ipv4Net], server: Ipv4Net) -> Option<Ipv4Net> {
    let taken = |ip: &Ipv4Addr| {
        *ip == server.addr()
            || used.iter().any(|net| match net.prefix_len() > server.prefix_len() {
                true => net.contains(ip),
                false => net.addr() == *ip,
            })
    };
    let free = server.hosts().find(|ip| !taken(ip))?;
    Ipv4Net::new(free, server.prefix_len()).ok()
}

/// Primeira rede `10.N.0.0/24` que não se sobrepõe a nenhuma conhecida.
pub fn free_subnet(taken: &[Ipv4Net]) -> Option<Ipv4Net> {
    let order = (10..=250).step_by(10).chain((11..=254).filter(|n| n % 10 != 0));
    let mut nets = order.filter_map(|n| Ipv4Net::new(Ipv4Addr::new(10, n, 0, 0), 24).ok());
    let clash = |net: &Ipv4Net| {
        taken.iter().filter(|t| t.prefix_len() > 0).any(|t| t.contains(&net.network()) || net.contains(&t.addr()))
    };
    nets.find(|net| !clash(net))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerConf {
    pub key: WgKey,
    pub name: Option<Name>,
    pub address: Ipv4Addr,
}

/// Acrescenta o participante ao fim do arquivo. Se a chave já existir, substitui o bloco dela.
pub fn add_peer(conf: &str, peer: &PeerConf) -> String {
    let mut text = remove_peer(conf, &peer.key);
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    let name = peer.name.as_ref().map(|name| format!("# {name}\n")).unwrap_or_default();
    text + &format!("\n[Peer]\n{name}PublicKey = {}\nAllowedIPs = {}/32\n", peer.key, peer.address)
}

/// Remove o bloco do participante, com os comentários dele. O resto do arquivo não muda.
pub fn remove_peer(conf: &str, key: &WgKey) -> String {
    let lines: Vec<&str> = conf.split_inclusive('\n').collect();
    let mut starts: Vec<usize> = (0..lines.len()).filter(|i| lines[*i].trim_start().starts_with('[')).collect();
    for start in &mut starts {
        while *start > 0 && lines[*start - 1].trim_start().starts_with('#') {
            *start -= 1;
        }
    }
    starts.dedup();
    let first = starts.first().copied().unwrap_or(lines.len());
    let mut kept = lines[..first].concat();
    for (i, start) in starts.iter().enumerate() {
        let block = &lines[*start..starts.get(i + 1).copied().unwrap_or(lines.len())];
        let is_peer = |line: &&str| {
            line.split_once('=').is_some_and(|(name, value)| name.trim() == "PublicKey" && value.trim() == key.as_str())
        };
        if !block.iter().any(is_peer) {
            kept.push_str(&block.concat());
        }
    }
    kept
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceSeen {
    pub name: String,
    pub key: WgKey,
    pub port: u16,
    pub peers: Vec<PeerSeen>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerSeen {
    pub key: WgKey,
    pub endpoint: Option<String>,
    pub allowed: Vec<Ipv4Net>,
    /// Último contato, em segundos desde 1970.
    pub last_seen: Option<i64>,
    pub rx: u64,
    pub tx: u64,
}

/// Lê `wg show all dump`. As colunas de segredos são ignoradas e podem vir trocadas por `-`.
pub fn parse_dump(text: &str) -> Vec<InterfaceSeen> {
    let mut interfaces: Vec<InterfaceSeen> = Vec::new();
    for line in text.lines() {
        match line.split('\t').collect::<Vec<_>>()[..] {
            [name, _, key, port, _] => {
                if let (Ok(key), Ok(port)) = (WgKey::try_from(key.to_owned()), port.parse()) {
                    interfaces.push(InterfaceSeen { name: name.into(), key, port, peers: Vec::new() });
                }
            }
            [name, key, _, endpoint, allowed, seen, rx, tx, _] => {
                let owner = interfaces.iter_mut().find(|i| i.name == name);
                if let (Some(owner), Ok(key)) = (owner, WgKey::try_from(key.to_owned())) {
                    owner.peers.push(PeerSeen {
                        key,
                        endpoint: (endpoint != "(none)").then(|| endpoint.to_owned()),
                        allowed: allowed.split(',').filter_map(|net| net.parse().ok()).collect(),
                        last_seen: seen.parse().ok().filter(|at| *at > 0),
                        rx: rx.parse().unwrap_or(0),
                        tx: tx.parse().unwrap_or(0),
                    });
                }
            }
            _ => {}
        }
    }
    interfaces
}
