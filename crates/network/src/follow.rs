//! Descobre o endereço atual de cada máquina e decide se uma regra deve acompanhá-lo.

use std::net::Ipv4Addr;

use ipnet::Ipv4Net;

type Mac = [u8; 6];

/// Placas de rede de uma máquina, lidas do arquivo de configuração dela.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestNet {
    pub vmid: u32,
    pub name: Option<String>,
    pub macs: Vec<Mac>,
    /// Endereços fixos de container.
    pub fixed: Vec<Ipv4Addr>,
}

impl GuestNet {
    pub fn parse(vmid: u32, conf: &str) -> Self {
        let mut guest = Self { vmid, name: None, macs: Vec::new(), fixed: Vec::new() };
        // Depois da primeira seção vêm os snapshots, com a configuração antiga.
        for line in conf.lines().take_while(|line| !line.starts_with('[')) {
            let Some((key, value)) = line.split_once(':') else { continue };
            let value = value.trim();
            match key {
                "hostname" | "name" => guest.name = Some(value.to_owned()),
                _ if key.strip_prefix("net").is_some_and(|n| n.parse::<u8>().is_ok()) => {
                    for (option, value) in value.split(',').filter_map(|part| part.split_once('=')) {
                        guest.macs.extend(parse_mac(value));
                        if option == "ip" {
                            guest.fixed.extend(value.parse::<Ipv4Net>().map(|net| net.addr()));
                        }
                    }
                }
                _ => {}
            }
        }
        guest
    }
}

fn parse_mac(text: &str) -> Option<Mac> {
    let bytes: Option<Vec<u8>> = text.split(':').map(|part| u8::from_str_radix(part, 16).ok()).collect();
    bytes?.try_into().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Neighbor {
    pub ip: Ipv4Addr,
    pub mac: Mac,
    /// Confirmado há pouco. As demais entradas podem ser de um endereço que a máquina já largou.
    pub fresh: bool,
}

/// Lê `ip neigh`.
pub fn parse_neighbors(text: &str) -> Vec<Neighbor> {
    let neighbor = |line: &str| {
        let words: Vec<_> = line.split_whitespace().collect();
        let mac = words.iter().position(|w| *w == "lladdr").and_then(|i| words.get(i + 1))?;
        let fresh = matches!(*words.last()?, "REACHABLE" | "DELAY" | "PROBE" | "PERMANENT");
        Some(Neighbor { ip: words.first()?.parse().ok()?, mac: parse_mac(mac)?, fresh })
    };
    text.lines().filter_map(neighbor).collect()
}

/// Endereço visto em uso. `vmid` vazio é um aparelho que não é máquina do Proxmox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sighting {
    pub vmid: Option<u32>,
    pub ip: Ipv4Addr,
    pub fresh: bool,
}

pub fn sightings(guests: &[GuestNet], neighbors: &[Neighbor]) -> Vec<Sighting> {
    let owner = |mac: &Mac| guests.iter().find(|g| g.macs.contains(mac)).map(|g| g.vmid);
    let fixed =
        guests.iter().flat_map(|g| g.fixed.iter().map(|ip| Sighting { vmid: Some(g.vmid), ip: *ip, fresh: true }));
    let seen = neighbors.iter().map(|n| Sighting { vmid: owner(&n.mac), ip: n.ip, fresh: n.fresh });
    fixed.chain(seen).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lan {
    pub server: Ipv4Net,
    pub router: Option<Ipv4Addr>,
}

impl Lan {
    /// O endereço pode ser de uma máquina desta rede.
    pub fn allows(&self, ip: Ipv4Addr) -> bool {
        self.server.contains(&ip)
            && ![self.server.addr(), self.server.network(), self.server.broadcast()].contains(&ip)
            && self.router != Some(ip)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Keep,
    /// Endereço novo visto uma vez; falta confirmar na próxima leitura.
    Wait(Ipv4Addr),
    Move(Ipv4Addr),
    Warn(FollowIssue),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowIssue {
    OutsideLan,
    AddressTaken { vmid: Option<u32> },
}

/// `last` é o endereço devolvido por [`Decision::Wait`] na leitura anterior.
pub fn decide(current: Ipv4Addr, vmid: u32, seen: &[Sighting], last: Option<Ipv4Addr>, lan: &Lan) -> Decision {
    let fresh = || seen.iter().filter(|s| s.fresh);
    let mine = || fresh().filter(|s| s.vmid == Some(vmid)).map(|s| s.ip);
    let taken =
        |ip| fresh().find(|s| s.ip == ip && s.vmid != Some(vmid)).map(|s| FollowIssue::AddressTaken { vmid: s.vmid });
    if mine().any(|ip| ip == current) || mine().next().is_none() {
        return taken(current).map_or(Decision::Keep, Decision::Warn);
    }
    let allowed = || mine().filter(|ip| lan.allows(*ip));
    // Com mais de um endereço, fica com o que já estava sendo confirmado.
    let Some(next) = allowed().find(|ip| Some(*ip) == last).or_else(|| allowed().min()) else {
        return Decision::Warn(FollowIssue::OutsideLan);
    };
    match taken(next) {
        Some(issue) => Decision::Warn(issue),
        None if last == Some(next) => Decision::Move(next),
        None => Decision::Wait(next),
    }
}
