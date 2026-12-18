//! Portas encaminhadas: conferir, aplicar nas máquinas e só então gravar.

use std::net::Ipv4Addr;
use std::sync::Arc;

use ipnet::Ipv4Net;
use network::follow::{GuestNet, parse_neighbors};
use network::machine::{addresses, listeners};
use network::{Owner, Path, Snapshot, VpsNet, apply_input, host_chains, vps_chains};
use protocol::network::{ForwardInput, NetErrorCode, PeerRole, Reach, Seen, Target};

use super::refresh::host_rules;
use super::{APPLY_LIMIT, Net, Outcome, Refusal};
use crate::run::{Runner, Script, State};
use crate::store::{Forward, ForwardSeen, Peer, Stored, Vps};

pub(super) fn rule(f: &Stored<Forward>) -> network::Forward {
    let c = &f.config;
    network::Forward {
        id: f.id,
        port: c.port,
        protocol: c.protocol,
        path: c.path,
        target: c.address,
        target_port: c.target_port,
        enabled: c.enabled,
    }
}

/// Sub-rede do túnel de uma VPS, como `10.10.0.0/24`.
pub(super) fn subnet(vps: &Vps) -> Option<Ipv4Net> {
    vps.address.as_deref()?.parse::<Ipv4Net>().ok().map(|n| n.trunc())
}

fn peer_ip(address: &str) -> Option<Ipv4Addr> {
    address.split('/').next()?.parse().ok()
}

fn in_use(detail: impl Into<String>) -> Refusal {
    Refusal::with(NetErrorCode::PortInUse, detail)
}

pub(super) struct Machine {
    pub(super) runner: Arc<dyn Runner>,
    pub(super) state: State,
}

impl Net {
    pub(super) async fn machine(&self, runner: Arc<dyn Runner>) -> Outcome<Machine> {
        let state = Self::read_state(runner.as_ref()).await?;
        Ok(Machine { runner, state })
    }

    /// Recria as nossas cadeias e liga os ganchos, depois grava para valer ao reiniciar.
    async fn push(machine: &Machine, chains: &network::Chains) -> Outcome<()> {
        let rules = machine.state.rules.as_deref().ok_or(Refusal::with(NetErrorCode::Failed, "no_iptables"))?;
        let input = apply_input(chains, &Snapshot::parse(rules), Some(Owner::ProxHaven));
        machine.runner.run(&Script::ApplyChains(input), APPLY_LIMIT).await?;
        machine.runner.run(&Script::Persist, APPLY_LIMIT).await?;
        Ok(())
    }

    pub(super) async fn push_vps(machine: &Machine, vps: &Stored<Vps>, forwards: &[Stored<Forward>]) -> Outcome<()> {
        let c = &vps.config;
        let (Some(public), Some(wg)) = (c.public.clone(), c.wg.clone()) else {
            return Err(Refusal::with(NetErrorCode::Failed, "vps_not_ready"));
        };
        let list: Vec<_> = forwards.iter().filter(|f| f.config.vps == vps.id).map(rule).collect();
        Self::push(machine, &vps_chains(&list, &VpsNet { public, wg, gateway: c.gateway })).await
    }

    pub(super) async fn push_host(
        machine: &Machine,
        all_vps: &[Stored<Vps>],
        forwards: &[Stored<Forward>],
    ) -> Outcome<()> {
        Self::push(machine, &host_chains(&host_rules(all_vps, forwards))).await
    }

    pub(super) async fn save_forward(&self, expected: u64, input: ForwardInput) -> Outcome<()> {
        self.editable()?;
        let (all_vps, peers, forwards) =
            self.store.read(|v| Ok((v.list::<Vps>()?, v.list::<Peer>()?, v.list::<Forward>()?)))?;
        let vps = all_vps.iter().find(|v| v.id == input.vps).ok_or(Refusal::new(NetErrorCode::NotFound))?;
        let old = match input.id {
            Some(id) => Some(forwards.iter().find(|f| f.id == id).ok_or(Refusal::new(NetErrorCode::NotFound))?),
            None => None,
        };
        if old.is_some_and(|o| o.config.vps != input.vps) {
            return Err(Refusal::with(NetErrorCode::InvalidTarget, "vps"));
        }
        let net = subnet(&vps.config).ok_or(Refusal::with(NetErrorCode::Failed, "vps_not_ready"))?;
        let remote = self.machine(self.vps_runner(vps)?).await?;
        let mut host: Option<Machine> = None;

        let guest_peer = |vmid: u32| {
            peers
                .iter()
                .find(|p| p.config.vps == vps.id && p.config.role == PeerRole::Guest { vmid })
                .and_then(|p| peer_ip(&p.config.address))
        };
        let address = match input.target {
            Target::Address { ip } => ip,
            Target::Guest { vmid } => match guest_peer(vmid).filter(|_| input.path != Some(Path::Host)) {
                Some(ip) => ip,
                None => {
                    let conf = self.machines.guest_conf(vmid).ok_or(Refusal::new(NetErrorCode::InvalidTarget))?;
                    let guest = GuestNet::parse(vmid, &conf);
                    match guest.fixed.first() {
                        Some(ip) => *ip,
                        None => {
                            let machine = self.machine(self.machines.host()).await?;
                            let seen = parse_neighbors(&machine.state.neighbors);
                            host = Some(machine);
                            let found = seen.iter().find(|n| n.fresh && guest.macs.contains(&n.mac));
                            found.map(|n| n.ip).ok_or(Refusal::new(NetErrorCode::AddressUnknown))?
                        }
                    }
                }
            },
        };
        let path = input.path.unwrap_or(if net.contains(&address) { Path::Direct } else { Path::Host });
        match path {
            Path::Direct if !net.contains(&address) => {
                return Err(Refusal::with(NetErrorCode::InvalidTarget, "tunnel"));
            }
            Path::Host if net.contains(&address) => return Err(Refusal::with(NetErrorCode::InvalidTarget, "lan")),
            Path::Host => {
                let c = &vps.config;
                if c.gateway.is_none() || c.host_wg.is_none() || c.host_lan.is_none() {
                    return Err(Refusal::new(NetErrorCode::NoGateway));
                }
            }
            Path::Direct => {}
        }
        let id = match old {
            Some(o) => o.id,
            None => self.store.read(|v| v.next_id::<Forward>())?,
        };
        let config = Forward {
            vps: vps.id,
            port: input.port,
            protocol: input.protocol,
            target: input.target,
            target_port: input.target_port,
            path,
            path_fixed: input.path.is_some(),
            description: input.description,
            enabled: input.enabled,
            address,
        };

        let host_involved = path == Path::Host || old.is_some_and(|o| o.config.path == Path::Host);
        if host_involved && host.is_none() {
            host = Some(self.machine(self.machines.host()).await?);
        }
        if path == Path::Host {
            let lan = vps.config.host_lan.as_ref();
            let state = &host.as_ref().map(|h| &h.state);
            let allowed = state
                .map(|s| addresses(&s.addresses))
                .is_some_and(|list| list.iter().any(|(iface, n)| Some(iface) == lan && n.contains(&address)));
            if !allowed {
                return Err(Refusal::with(NetErrorCode::InvalidTarget, "lan"));
            }
        }
        if config.enabled {
            self.check_free(&config, id, vps, &all_vps, &forwards, &remote, host.as_ref())?;
        }

        let mut next: Vec<Stored<Forward>> = forwards.iter().filter(|f| f.id != id).cloned().collect();
        next.push(Stored { id, config: config.clone(), seen: ForwardSeen::default() });
        Self::push_vps(&remote, vps, &next).await?;
        if let Some(host) = host.as_ref().filter(|_| host_involved)
            && let Err(refusal) = Self::push_host(host, &all_vps, &next).await
        {
            if let Err(undo) = Self::push_vps(&remote, vps, &forwards).await {
                tracing::error!(?undo, "não foi possível desfazer a regra na VPS");
            }
            return Err(refusal);
        }
        self.store.change(expected, |tx| match old {
            Some(_) => tx.update(id, &config),
            None => tx.add(Some(id), &config).map(|_| ()),
        })?;

        let on = if config.enabled { Seen::Active } else { Seen::Disabled };
        let reach = match (config.enabled, config.protocol) {
            (false, _) => Reach::Untested,
            (true, network::Protocol::Udp) => Reach::NotTestable,
            (true, _) => self.machines.reach(&vps.config.host, config.port).await,
        };
        let seen = ForwardSeen { on_vps: on, on_host: (path == Path::Host).then_some(on), reach };
        self.store.saw::<Forward>(id, &seen)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn check_free(
        &self,
        config: &Forward,
        id: i64,
        vps: &Stored<Vps>,
        all_vps: &[Stored<Vps>],
        forwards: &[Stored<Forward>],
        remote: &Machine,
        host: Option<&Machine>,
    ) -> Outcome<()> {
        let clash = |f: &&Stored<Forward>| {
            f.id != id
                && f.config.enabled
                && f.config.port == config.port
                && f.config.protocol.overlaps(config.protocol)
        };
        if let Some(other) = forwards.iter().filter(|f| f.config.vps == vps.id).find(clash) {
            return Err(in_use(format!("forward:{}", other.id)));
        }
        for listener in listeners(&remote.state.sockets) {
            let same = config.protocol.each().contains(&listener.protocol) && listener.port == config.port.get();
            if same {
                return Err(in_use(format!("program:{}", listener.program.unwrap_or_default())));
            }
        }
        let rules = remote.state.rules.as_deref().unwrap_or_default();
        if Snapshot::parse(rules).foreign().iter().any(|r| r.covers(config.port, config.protocol)) {
            return Err(in_use("rule"));
        }
        if config.path == Path::Host {
            let wg = vps.config.host_wg.as_ref();
            let same_tunnel = |f: &&Stored<Forward>| {
                f.config.path == Path::Host
                    && all_vps.iter().any(|v| v.id == f.config.vps && v.config.host_wg.as_ref() == wg)
            };
            if let Some(other) = forwards.iter().filter(same_tunnel).find(clash) {
                return Err(in_use(format!("forward:{}", other.id)));
            }
            let rules = host.and_then(|h| h.state.rules.as_deref()).unwrap_or_default();
            let foreign = Snapshot::parse(rules);
            let hit = foreign.foreign().iter().any(|r| {
                (r.iface.is_none() || r.iface.as_deref() == wg.map(|w| w.as_str()))
                    && r.covers(config.port, config.protocol)
            });
            if hit {
                return Err(in_use("host_rule"));
            }
        }
        Ok(())
    }

    pub(super) async fn remove_forward(&self, expected: u64, id: i64) -> Outcome<()> {
        self.editable()?;
        let (all_vps, forwards) = self.store.read(|v| Ok((v.list::<Vps>()?, v.list::<Forward>()?)))?;
        let old = forwards.iter().find(|f| f.id == id).ok_or(Refusal::new(NetErrorCode::NotFound))?;
        let vps = all_vps.iter().find(|v| v.id == old.config.vps).ok_or(Refusal::new(NetErrorCode::NotFound))?;
        let next: Vec<_> = forwards.iter().filter(|f| f.id != id).cloned().collect();
        let remote = self.machine(self.vps_runner(vps)?).await?;
        let host = match old.config.path {
            Path::Host => Some(self.machine(self.machines.host()).await?),
            Path::Direct => None,
        };
        Self::push_vps(&remote, vps, &next).await?;
        if let Some(host) = &host
            && let Err(refusal) = Self::push_host(host, &all_vps, &next).await
        {
            if let Err(undo) = Self::push_vps(&remote, vps, &forwards).await {
                tracing::error!(?undo, "não foi possível desfazer a remoção na VPS");
            }
            return Err(refusal);
        }
        self.store.change(expected, |tx| tx.remove::<Forward>(id))?;
        Ok(())
    }

    /// Aplica de novo o cadastro, numa VPS ou em todas, e no servidor.
    pub(super) async fn reapply(&self, only: Option<i64>) -> Outcome<()> {
        self.editable()?;
        let (all_vps, forwards) = self.store.read(|v| Ok((v.list::<Vps>()?, v.list::<Forward>()?)))?;
        if only.is_some_and(|id| !all_vps.iter().any(|v| v.id == id)) {
            return Err(Refusal::new(NetErrorCode::NotFound));
        }
        let ready =
            |v: &&Stored<Vps>| v.config.public.is_some() && v.config.wg.is_some() && v.config.host_key.is_some();
        for vps in all_vps.iter().filter(|v| only.is_none_or(|id| id == v.id)).filter(ready) {
            let remote = self.machine(self.vps_runner(vps)?).await?;
            Self::push_vps(&remote, vps, &forwards).await?;
        }
        let host = self.machine(self.machines.host()).await?;
        Self::push_host(&host, &all_vps, &forwards).await?;
        drop(host);
        self.refresh().await;
        Ok(())
    }
}
