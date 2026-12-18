//! Tela da área de rede, montada do cadastro e do que foi visto.

use protocol::network::{
    AccountView, ForwardView, NetIssue, NetworkView, PeerView, Seen, Stage, TunnelState, TunnelView, VpsState, VpsView,
};

use super::Live;
use crate::store::{Account, Forward, Peer, StoreError, Tunnel, View, Vps};

pub(super) fn build(v: &View<'_>, live: &Live, legacy_present: bool) -> Result<NetworkView, StoreError> {
    let (vps, peers, forwards) = (v.list::<Vps>()?, v.list::<Peer>()?, v.list::<Forward>()?);
    let (accounts, tunnels) = (v.list::<Account>()?, v.list::<Tunnel>()?);
    let mut takeover = v.takeover()?.view;
    if takeover.stage == Stage::Idle && !legacy_present {
        takeover.stage = Stage::NotNeeded;
    }
    let editable = matches!(takeover.stage, Stage::NotNeeded | Stage::Done { .. });

    let mut issues = Vec::new();
    for f in forwards.iter().filter(|f| f.config.enabled) {
        let broken = |seen: Seen| matches!(seen, Seen::Missing | Seen::Partial);
        if broken(f.seen.on_vps) || f.seen.on_host.is_some_and(broken) {
            issues.push(NetIssue::RuleMissing { forward: f.id });
        }
    }
    issues.extend(vps.iter().filter(|s| s.seen.state == VpsState::NoAnswer).map(|s| NetIssue::VpsSilent { vps: s.id }));
    issues.extend(
        tunnels.iter().filter(|t| t.seen.state == TunnelState::Down).map(|t| NetIssue::TunnelDown { tunnel: t.id }),
    );
    let mut follow: Vec<_> = live.follow.iter().collect();
    follow.sort_by_key(|(id, _)| **id);
    issues.extend(follow.into_iter().map(|(_, issue)| issue.clone()));
    if live.legacy_running && editable && legacy_present {
        issues.push(NetIssue::LegacyRunning);
    }

    let vps = vps
        .iter()
        .map(|s| {
            let c = &s.config;
            let mut list: Vec<PeerView> = peers
                .iter()
                .filter(|p| p.config.vps == s.id)
                .map(|p| PeerView {
                    key: p.config.key.clone(),
                    name: p.config.name.as_ref().map(|n| n.as_str().to_owned()),
                    address: p.config.address.clone(),
                    role: p.config.role,
                    last_seen: p.seen.last_seen,
                    rx: p.seen.rx,
                    tx: p.seen.tx,
                })
                .collect();
            list.extend(s.seen.others.iter().cloned());
            VpsView {
                id: s.id,
                name: c.name.as_str().to_owned(),
                host: c.host.clone(),
                port: c.port,
                user: c.user.clone(),
                state: s.seen.state,
                seen_host_key: s.seen.host_key.as_deref().and_then(crate::run::fingerprint),
                address: c.address.clone(),
                gateway: c.gateway,
                public: c.public.clone(),
                checked_at: s.seen.checked_at,
                peers: list,
            }
        })
        .collect();

    let forwards = forwards
        .into_iter()
        .map(|f| {
            let c = f.config;
            ForwardView {
                id: f.id,
                vps: c.vps,
                port: c.port,
                protocol: c.protocol,
                target: c.target,
                target_port: c.target_port,
                path: c.path,
                path_fixed: c.path_fixed,
                description: c.description.map(|d| d.as_str().to_owned()),
                enabled: c.enabled,
                address: c.address,
                on_vps: f.seen.on_vps,
                on_host: f.seen.on_host,
                reach: f.seen.reach,
            }
        })
        .collect();

    let mut tunnel_views: Vec<TunnelView> = tunnels
        .into_iter()
        .map(|t| TunnelView {
            id: Some(t.id),
            account: t.config.account,
            tunnel: t.config.tunnel,
            name: t.config.name,
            place: t.config.place,
            state: t.seen.state,
            routes: t.seen.routes,
        })
        .collect();
    for account in &accounts {
        let adopted: Vec<_> = tunnel_views.iter().map(|t| t.tunnel.clone()).collect();
        tunnel_views.extend(account.seen.others.iter().filter(|t| !adopted.contains(&t.tunnel)).cloned());
    }
    let accounts = accounts
        .into_iter()
        .map(|a| AccountView { id: a.id, name: a.config.name.as_str().to_owned(), missing: a.seen.missing })
        .collect();

    Ok(NetworkView {
        revision: v.revision()?,
        editable,
        vps,
        forwards,
        accounts,
        tunnels: tunnel_views,
        issues,
        takeover,
    })
}
