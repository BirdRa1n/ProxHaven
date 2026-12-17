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
    DisabledButActiveOnHost { port: u16, protocol: Proto },
    HostRuleWithoutRecord { port: u16, protocol: Proto, target: String },
    UnknownTarget { port: u16, target: String },
    TunnelWithoutGuest { name: String },
    GuestMissing { vmid: u32, name: String },
    MissingSecret { entity: Entity, name: String },
}

/// Máquina que existe hoje no Proxmox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownGuest {
    pub vmid: u32,
    pub name: String,
    pub ip: Option<String>,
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

    let rules = tally(&data.rules, |rule| {
        let before = issues.len();
        issues.extend(leftovers(rule, data));
        let vmid = rule.vmid.or_else(|| registered(rule.guest_id?).map(|g| g.vmid));
        if let Some(target) = &rule.target_ip {
            let by_address = guests.iter().any(|g| g.ip.as_ref() == Some(target))
                || data.guests.iter().any(|g| g.wg_ip.as_ref() == Some(target) && exists(g.vmid));
            if !by_address && !vmid.is_some_and(exists) {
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
    let routes = tally(&data.routes, |r| data.tunnels.iter().any(|t| t.id == r.tunnel_id));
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

/// Regra desativada no painel, mas ainda ativa no host, sem outra que justifique a porta.
fn leftovers(rule: &LegacyRule, data: &LegacyData) -> Vec<Issue> {
    if rule.enabled {
        return Vec::new();
    }
    let active = |protocol: Proto| {
        data.host_rules.iter().any(|host| {
            host.protocol == protocol
                && same_rule(rule, host)
                && !data.rules.iter().any(|other| other.enabled && other.port == rule.port && same_rule(other, host))
        })
    };
    let protocols = rule.protocols.iter().copied().filter(|p| active(*p));
    protocols.map(|protocol| Issue::DisabledButActiveOnHost { port: rule.port, protocol }).collect()
}
