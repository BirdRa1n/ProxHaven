use std::collections::BTreeMap;

use serde::Serialize;

use crate::{HostRule, LegacyData, LegacyRule, Proto};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Entity {
    Vps,
    Rules,
    Guests,
    Tunnels,
    Routes,
    Credentials,
    Sites,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Count {
    pub total: u32,
    pub ready: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Issue {
    DisabledButActiveOnHost {
        port: u16,
        protocol: Proto,
    },
    HostRuleWithoutRecord {
        port: u16,
        protocol: Proto,
        target: String,
    },
    /// Regra do servidor na porta de uma regra cadastrada, mas com outro destino.
    HostRuleDifferentTarget {
        port: u16,
        protocol: Proto,
        registered: String,
        active: String,
    },
    UnknownTarget {
        port: u16,
        target: String,
    },
    TunnelWithoutGuest {
        name: String,
    },
    RouteWithoutTunnel {
        url: String,
    },
    GuestMissing {
        vmid: u32,
        name: String,
    },
    MissingSecret {
        entity: Entity,
        name: String,
    },
}

/// Máquina que existe hoje no Proxmox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownGuest {
    pub vmid: u32,
    pub name: String,
    pub ip: Option<String>,
    /// Endereços de WireGuard já conhecidos, sem a máscara.
    pub wg_ips: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MigrationReport {
    pub counts: BTreeMap<Entity, Count>,
    pub issues: Vec<Issue>,
}

pub fn report(data: &LegacyData, guests: &[KnownGuest]) -> MigrationReport {
    let mut issues = Vec::new();
    let exists = |vmid: u32| guests.iter().any(|g| g.vmid == vmid);
    let registered = |id: i64| data.guests.iter().find(|g| g.id == id);
    let linked =
        |rule: &LegacyRule| rule.vmid.or_else(|| registered(rule.guest_id?).map(|g| g.vmid)).is_some_and(exists);

    let rules = tally(&data.rules, |rule| {
        let before = issues.len();
        issues.extend(leftovers(rule, data));
        if let Some(target) = &rule.target_ip {
            let by_address = guests.iter().any(|g| g.ip.as_ref() == Some(target) || g.wg_ips.contains(target))
                || data.guests.iter().any(|g| g.wg_ip.as_ref() == Some(target) && exists(g.vmid));
            // Basta uma regra ligar o endereço a uma máquina para ele valer nas demais.
            let by_rule = || data.rules.iter().any(|r| r.target_ip.as_ref() == Some(target) && linked(r));
            if !by_address && !by_rule() {
                issues.push(Issue::UnknownTarget { port: rule.port, target: target.clone() });
            }
        }
        issues.len() == before
    });
    for host in &data.host_rules {
        if !data.rules.iter().any(|rule| same_rule(rule, host)) {
            issues.push(Issue::HostRuleWithoutRecord {
                port: host.port,
                protocol: host.protocol,
                target: host.target.clone(),
            });
        }
        for issue in conflicts(host, data) {
            if !issues.contains(&issue) {
                issues.push(issue);
            }
        }
    }
    let known = tally(&data.guests, |guest| {
        let found = exists(guest.vmid);
        if !found {
            let name = guest.name.clone().unwrap_or_default();
            issues.push(Issue::GuestMissing { vmid: guest.vmid, name });
        }
        found
    });
    let tunnels = tally(&data.tunnels, |tunnel| {
        let placed = tunnel.guest_id.and_then(registered).is_some();
        if !placed {
            issues.push(Issue::TunnelWithoutGuest { name: tunnel.name.clone() });
        }
        secret(&mut issues, tunnel.has_token, Entity::Tunnels, &tunnel.name) && placed
    });
    let vps = tally(&data.vps, |v| secret(&mut issues, v.has_key, Entity::Vps, &v.name));
    let credentials = tally(&data.credentials, |c| secret(&mut issues, c.has_token, Entity::Credentials, &c.name));
    let routes = tally(&data.routes, |route| {
        let found = data.tunnels.iter().any(|t| t.id == route.tunnel_id);
        if !found {
            issues.push(Issue::RouteWithoutTunnel { url: route.public_url.clone() });
        }
        found
    });
    let sites = tally(&data.sites, |_| true);

    MigrationReport {
        counts: BTreeMap::from([
            (Entity::Vps, vps),
            (Entity::Rules, rules),
            (Entity::Guests, known),
            (Entity::Tunnels, tunnels),
            (Entity::Routes, routes),
            (Entity::Credentials, credentials),
            (Entity::Sites, sites),
        ]),
        issues,
    }
}

fn tally<T>(items: &[T], mut ready: impl FnMut(&T) -> bool) -> Count {
    Count { total: items.len() as u32, ready: items.iter().filter(|item| ready(item)).count() as u32 }
}

fn secret(issues: &mut Vec<Issue>, present: bool, entity: Entity, name: &str) -> bool {
    if !present {
        issues.push(Issue::MissingSecret { entity, name: name.to_owned() });
    }
    present
}

fn same_rule(rule: &LegacyRule, host: &HostRule) -> bool {
    (host.port..=host.port_end).contains(&rule.port) && rule.protocols.contains(&host.protocol)
}

fn target_port(rule: &LegacyRule) -> u16 {
    rule.target_port.filter(|port| *port != 0).unwrap_or(rule.port)
}

/// Mesma porta e mesmo destino. Sem destino cadastrado não há o que comparar.
fn same_target(rule: &LegacyRule, host: &HostRule) -> bool {
    let Some(ip) = &rule.target_ip else { return true };
    let (address, ports) = host.target.split_once(':').unwrap_or((&host.target, ""));
    let (first, last) = ports.split_once('-').unwrap_or((ports, ports));
    let port = target_port(rule);
    let same_port = match (first.parse::<u16>(), last.parse::<u16>()) {
        (Ok(first), Ok(last)) => (first..=last).contains(&port),
        // Sem porta no destino, o iptables mantém a original.
        _ => port == rule.port,
    };
    address == ip && same_port
}

/// Portas cadastradas que a regra do servidor leva a um destino que nenhum cadastro tem.
fn conflicts(host: &HostRule, data: &LegacyData) -> Vec<Issue> {
    let mut by_port: BTreeMap<u16, Vec<&LegacyRule>> = BTreeMap::new();
    for rule in data.rules.iter().filter(|rule| same_rule(rule, host)) {
        by_port.entry(rule.port).or_default().push(rule);
    }
    let conflict = |(port, rules): (u16, Vec<&LegacyRule>)| {
        if rules.iter().any(|rule| same_target(rule, host)) {
            return None;
        }
        let rule = rules.iter().find(|rule| rule.enabled).or(rules.first())?;
        let registered = format!("{}:{}", rule.target_ip.as_deref()?, target_port(rule));
        let active = host.target.clone();
        Some(Issue::HostRuleDifferentTarget { port, protocol: host.protocol, registered, active })
    };
    by_port.into_iter().filter_map(conflict).collect()
}

/// Regra desativada no painel, mas ainda ativa no host, sem outra que a justifique.
fn leftovers(rule: &LegacyRule, data: &LegacyData) -> Vec<Issue> {
    if rule.enabled {
        return Vec::new();
    }
    let active = |protocol: Proto| {
        data.host_rules.iter().any(|host| {
            host.protocol == protocol
                && same_rule(rule, host)
                && same_target(rule, host)
                && !data.rules.iter().any(|other| {
                    other.enabled && other.port == rule.port && same_rule(other, host) && same_target(other, host)
                })
        })
    };
    let protocols = rule.protocols.iter().copied().filter(|p| active(*p));
    protocols.map(|protocol| Issue::DisabledButActiveOnHost { port: rule.port, protocol }).collect()
}
