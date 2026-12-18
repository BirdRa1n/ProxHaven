//! Leitura periódica das máquinas: estado das VPS, dos participantes e das regras.

use network::wg::parse_dump;
use network::{HostNet, RuleState, VpsNet, host_chains, vps_chains};
use protocol::network::{PeerRole, PeerView, Reach, Seen, VpsState};

use super::{Net, READ_LIMIT, now, ports::rule, snapshot_of_owner};
use crate::run::{LegacyAction, RunError, Script};
use crate::store::{Forward, ForwardSeen, Peer, PeerSeen, Stored, Vps, VpsSeen};

pub(super) fn seen_of(state: RuleState) -> Seen {
    match state {
        RuleState::Active => Seen::Active,
        RuleState::Partial => Seen::Partial,
        RuleState::Missing => Seen::Missing,
        RuleState::Disabled => Seen::Disabled,
    }
}

impl Net {
    pub(super) async fn refresh(&self) {
        let Ok((all_vps, peers, forwards)) =
            self.store.read(|v| Ok((v.list::<Vps>()?, v.list::<Peer>()?, v.list::<Forward>()?)))
        else {
            return;
        };
        for vps in all_vps.iter().filter(|v| v.config.host_key.is_some()) {
            self.refresh_vps(vps, &peers, &forwards).await;
        }
        self.refresh_host(&all_vps, &forwards).await;
        self.refresh_cloudflare().await;
    }

    async fn refresh_vps(&self, vps: &Stored<Vps>, peers: &[Stored<Peer>], forwards: &[Stored<Forward>]) {
        let mut seen = VpsSeen { checked_at: Some(now()), host_key: vps.seen.host_key.clone(), ..VpsSeen::default() };
        let own: Vec<_> = forwards.iter().filter(|f| f.config.vps == vps.id).collect();
        let state = match self.vps_runner(vps) {
            Ok(runner) => match runner.run(&Script::ReadState, READ_LIMIT).await {
                Ok(output) => crate::run::State::parse(&output.stdout).ok_or(VpsState::NoAnswer),
                Err(RunError::HostKeyChanged) => Err(VpsState::HostKeyChanged),
                Err(RunError::Denied) => Err(VpsState::Denied),
                Err(_) => Err(VpsState::NoAnswer),
            },
            Err(_) => Err(VpsState::Denied),
        };
        let state = match state {
            Ok(state) => state,
            Err(code) => {
                seen.state = code;
                if code == VpsState::HostKeyChanged {
                    seen.host_key = self.presented_identity(vps).await;
                }
                for f in &own {
                    let mark = ForwardSeen { on_vps: Seen::NoAnswer, ..f.seen.clone() };
                    let _ = self.store.saw::<Forward>(f.id, &mark);
                }
                let _ = self.store.saw::<Vps>(vps.id, &seen);
                return;
            }
        };

        let c = &vps.config;
        let interfaces = state.wireguard.as_deref().map(parse_dump).unwrap_or_default();
        let wg = c.wg.as_ref().and_then(|name| interfaces.iter().find(|i| i.name == name.as_str()));
        seen.state = match (wg, c.gateway) {
            (None, _) => VpsState::NoWireguard,
            (Some(_), None) => VpsState::NotConnected,
            (Some(_), Some(_)) => VpsState::Ready,
        };
        if let Some(wg) = wg {
            for p in &wg.peers {
                match peers.iter().find(|known| known.config.vps == vps.id && known.config.key == p.key) {
                    Some(known) => {
                        let mark = PeerSeen { last_seen: p.last_seen, rx: p.rx, tx: p.tx };
                        let _ = self.store.saw::<Peer>(known.id, &mark);
                    }
                    None => seen.others.push(PeerView {
                        key: p.key.clone(),
                        name: None,
                        address: p.allowed.first().map(ToString::to_string).unwrap_or_default(),
                        role: PeerRole::Unknown,
                        last_seen: p.last_seen,
                        rx: p.rx,
                        tx: p.tx,
                    }),
                }
            }
        }

        if let (Some(rules), Some(public), Some(wg)) = (state.rules.as_deref(), &c.public, &c.wg) {
            let snapshot = snapshot_of_owner(rules);
            let list: Vec<_> = own.iter().map(|f| rule(f)).collect();
            let expected = vps_chains(&list, &VpsNet { public: public.clone(), wg: wg.clone(), gateway: c.gateway });
            for f in &own {
                let on_vps = seen_of(snapshot.state_of(&expected, f.id, f.config.enabled));
                let reach = if on_vps == f.seen.on_vps { f.seen.reach } else { Reach::Untested };
                let _ = self.store.saw::<Forward>(f.id, &ForwardSeen { on_vps, reach, ..f.seen.clone() });
            }
        }
        let _ = self.store.saw::<Vps>(vps.id, &seen);
    }

    /// Identidade que a máquina apresenta agora. Só lê: não envia a chave nem roda nada.
    async fn presented_identity(&self, vps: &Stored<Vps>) -> Option<String> {
        let mut stranger = vps.clone();
        stranger.config.host_key = None;
        match self.vps_runner(&stranger).ok()?.run(&Script::ReadState, READ_LIMIT).await {
            Err(RunError::HostKeyUnknown { key }) => Some(key),
            _ => None,
        }
    }

    async fn refresh_host(&self, all_vps: &[Stored<Vps>], forwards: &[Stored<Forward>]) {
        let host = self.machines.host();
        if self.legacy_db.exists()
            && let Ok(output) = host.run(&Script::Legacy(LegacyAction::Status), READ_LIMIT).await
        {
            self.live().legacy_running = output.stdout.lines().last().map(str::trim) == Some("active");
        }
        let list = host_rules(all_vps, forwards);
        if list.is_empty() {
            return;
        }
        let rules = match Self::read_state(host.as_ref()).await {
            Ok(state) => state.rules,
            Err(_) => None,
        };
        let expected = host_chains(&list);
        let snapshot = rules.as_deref().map(snapshot_of_owner);
        for (f, _) in &list {
            let Some(stored) = forwards.iter().find(|s| s.id == f.id) else { continue };
            let on_host = match &snapshot {
                Some(snapshot) => seen_of(snapshot.state_of(&expected, f.id, f.enabled)),
                None => Seen::NoAnswer,
            };
            let _ = self.store.saw::<Forward>(f.id, &ForwardSeen { on_host: Some(on_host), ..stored.seen.clone() });
        }
    }
}

/// Regras de caminho pelo servidor, com a interface de cada túnel.
pub(super) fn host_rules(all_vps: &[Stored<Vps>], forwards: &[Stored<Forward>]) -> Vec<(network::Forward, HostNet)> {
    forwards
        .iter()
        .filter(|f| f.config.path == network::Path::Host)
        .filter_map(|f| {
            let vps = all_vps.iter().find(|v| v.id == f.config.vps)?;
            let net = HostNet { wg: vps.config.host_wg.clone()?, lan: vps.config.host_lan.clone()? };
            Some((rule(f), net))
        })
        .collect()
}
