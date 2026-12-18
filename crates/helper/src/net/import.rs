//! Leitura do WG Manager para o cadastro, e o que não bate com o que roda nas máquinas.

use std::net::Ipv4Addr;
use std::path::Path as FsPath;

use legacy::{LegacySetup, Mode, VpsSetup, read_secrets, read_ssh_key};
use network::wg::parse_dump;
use network::{Iface, Name, Owner, PortNumber, Proto, Protocol, RuleState, Snapshot, VpsNet, host_chains, vps_chains};
use protocol::network::{
    Choice, Finding, FindingKind, NetErrorCode, PeerRole, Place, PlaceState, PlaceView, Stage, Target, TunnelPlace,
};
use pve_client::Secret;

use super::ports::rule;
use super::refresh::host_rules;
use super::{Net, Outcome, Refusal};
use crate::run::State;
use crate::store::{Account, Forward, Peer, Route, SecretOf, Stored, Tunnel, Tx, Vps};

fn protocol_of(list: &[Proto]) -> Option<Protocol> {
    match (list.contains(&Proto::Tcp), list.contains(&Proto::Udp)) {
        (true, true) => Some(Protocol::Both),
        (true, false) => Some(Protocol::Tcp),
        (false, true) => Some(Protocol::Udp),
        (false, false) => None,
    }
}

fn proto_of(p: Option<Proto>) -> Protocol {
    match p {
        Some(Proto::Tcp) => Protocol::Tcp,
        Some(Proto::Udp) => Protocol::Udp,
        None => Protocol::Both,
    }
}

fn name(text: &str, fallback: &str) -> Name {
    let text: String = text.chars().filter(|c| !c.is_control()).take(60).collect();
    Name::try_from(text).or_else(|_| Name::try_from(fallback.to_owned())).unwrap_or_else(|_| unreachable!())
}

/// Só `tipo base64`, mesmo que o WG Manager tenha guardado a linha inteira do `known_hosts`.
fn host_key(text: &str) -> Option<String> {
    let words: Vec<_> = text.split_whitespace().collect();
    let start = words.iter().position(|w| w.starts_with("ssh-") || w.starts_with("ecdsa-"))?;
    Some(format!("{} {}", words[start], words.get(start + 1)?))
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', ':']).next().unwrap_or(rest).to_owned()
}

fn finding(id: String, what: FindingKind, place: Option<Place>, line: Option<String>, choices: &[Choice]) -> Finding {
    // Perder os sites é decisão de quem usa, nunca um padrão.
    let choice = if matches!(what, FindingKind::SitesNotSupported { .. }) { None } else { choices.first().copied() };
    Finding { id, what, place, line, choices: choices.to_vec(), choice }
}

impl Net {
    /// Lê o WG Manager e as máquinas e monta de novo o cadastro. Pode ser repetido até a parada do WG Manager.
    pub(super) async fn inspect(&self, expected: u64) -> Outcome<()> {
        let mut takeover = self.store.read(|v| v.takeover())?;
        if !matches!(takeover.view.stage, Stage::Idle | Stage::Inspected | Stage::BackedUp | Stage::Undone) {
            return Err(Refusal::new(NetErrorCode::TakeoverOrder));
        }
        if !self.legacy_db.exists() {
            return Err(Refusal::with(NetErrorCode::NotFound, "legacy"));
        }
        let setup = self.read_legacy()?;
        let base = self.legacy_db.parent().unwrap_or(FsPath::new("/"));
        let known = self.store.read(|v| v.list::<Vps>())?;

        self.store.change(expected, |tx| {
            wipe(tx, &setup)?;
            import(tx, &setup, base, &known)
        })?;

        // Com o cadastro novo, lê as máquinas para achar o que não bate.
        let (all_vps, peers, forwards) =
            self.store.read(|v| Ok((v.list::<Vps>()?, v.list::<Peer>()?, v.list::<Forward>()?)))?;
        let host = Self::read_state(self.machines.host().as_ref()).await?;
        let mut findings = Vec::new();
        let mut places = Vec::new();
        let mut host_peers = Vec::new();
        for vps in &all_vps {
            let runner = self.vps_runner(vps)?;
            let state = Self::read_state(runner.as_ref())
                .await
                .map_err(|r| Refusal { detail: Some(format!("vps:{}", vps.id)), ..r })?;
            findings.extend(vps_findings(vps, &state, &peers, &forwards));
            places.push(PlaceView {
                place: Place::Vps { id: vps.id },
                name: vps.config.name.to_string(),
                state: PlaceState::Legacy,
                checks: Vec::new(),
            });
            if let (Some(wg), Some(ip)) = (&vps.config.host_wg, vps.config.gateway) {
                let link = host.wireguard.as_deref().map(parse_dump).unwrap_or_default();
                if let Some(i) = link.iter().find(|i| i.name == wg.as_str()) {
                    host_peers.push(Peer {
                        vps: vps.id,
                        key: i.key.clone(),
                        name: None,
                        address: format!("{ip}/32"),
                        role: PeerRole::Host,
                    });
                }
            }
        }
        let host_list = host_rules(&all_vps, &forwards);
        if !host_list.is_empty() || host.rules.as_deref().is_some_and(|r| Snapshot::parse(r).has_legacy()) {
            findings.extend(host_findings(&all_vps, &forwards, &host));
            places.push(PlaceView {
                place: Place::Host,
                name: "Proxmox".into(),
                state: PlaceState::Legacy,
                checks: Vec::new(),
            });
        }
        findings.extend(setup_findings(&setup));

        // Decisões já tomadas continuam valendo para o mesmo achado.
        for f in &mut findings {
            if let Some(old) = takeover
                .view
                .findings
                .iter()
                .find(|o| o.id == f.id)
                .filter(|o| o.choice.is_some_and(|c| f.choices.contains(&c)))
            {
                f.choice = old.choice;
            }
        }
        let revision = self.store.revision()?;
        self.store.change(revision, |tx| {
            for peer in &host_peers {
                if !peers.iter().any(|p| p.config.vps == peer.vps && p.config.key == peer.key) {
                    tx.add(None, peer)?;
                }
            }
            takeover.view.stage = Stage::Inspected;
            takeover.view.findings = findings;
            takeover.view.places = places;
            takeover.view.changes_since.clear();
            takeover.backup = None;
            tx.save_takeover(&takeover)
        })?;
        Ok(())
    }

    fn read_legacy(&self) -> Outcome<LegacySetup> {
        // Lê uma cópia: o WG Manager pode estar gravando.
        let dir = tempfile::Builder::new().prefix("legacy-").tempdir_in(self.work_dir()).map_err(|e| {
            tracing::error!(%e, "sem pasta temporária");
            Refusal::new(NetErrorCode::Failed)
        })?;
        let copy = dir.path().join("data.db");
        legacy::snapshot(&self.legacy_db, &copy).and_then(|()| read_secrets(&copy)).map_err(|error| {
            tracing::error!(%error, "falha ao ler o WG Manager");
            Refusal::with(NetErrorCode::Failed, "legacy_unreadable")
        })
    }

    pub(super) fn decide(&self, expected: u64, id: &str, choice: Choice) -> Outcome<()> {
        let mut takeover = self.store.read(|v| v.takeover())?;
        if !matches!(takeover.view.stage, Stage::Inspected | Stage::BackedUp | Stage::Done { .. }) {
            return Err(Refusal::new(NetErrorCode::TakeoverOrder));
        }
        let found =
            takeover.view.findings.iter_mut().find(|f| f.id == id).ok_or(Refusal::new(NetErrorCode::NotFound))?;
        if !found.choices.contains(&choice) {
            return Err(Refusal::new(NetErrorCode::InvalidTarget));
        }
        found.choice = Some(choice);
        self.store.change(expected, |tx| tx.save_takeover(&takeover))?;
        Ok(())
    }
}

/// Tira o que veio do WG Manager para importar de novo. O que foi criado no ProxHaven fica.
fn wipe(tx: &Tx<'_>, setup: &LegacySetup) -> crate::store::Result<()> {
    let legacy_tunnels: Vec<&str> = setup.tunnels.iter().filter_map(|t| t.tunnel_id.as_deref()).collect();
    let old: Vec<i64> = tx
        .list::<Tunnel>()?
        .iter()
        .filter(|t| legacy_tunnels.contains(&t.config.tunnel.as_str()))
        .map(|t| t.id)
        .collect();
    for r in tx.list::<Route>()?.iter().filter(|r| old.contains(&r.config.tunnel)) {
        tx.remove::<Route>(r.id)?;
    }
    for id in &old {
        tx.remove::<Tunnel>(*id)?;
    }
    let legacy_accounts: Vec<&str> = setup
        .credentials
        .iter()
        .filter_map(|c| c.account_id.as_deref())
        .chain(setup.tunnels.iter().filter_map(|t| t.account_id.as_deref()))
        .collect();
    let in_use: Vec<i64> = tx.list::<Tunnel>()?.iter().map(|t| t.config.account).collect();
    for a in tx.list::<Account>()? {
        if legacy_accounts.contains(&a.config.account.as_str()) && !in_use.contains(&a.id) {
            tx.remove::<Account>(a.id)?;
        }
    }
    for f in tx.list::<Forward>()? {
        tx.remove::<Forward>(f.id)?;
    }
    for p in tx.list::<Peer>()? {
        tx.remove::<Peer>(p.id)?;
    }
    for v in tx.list::<Vps>()? {
        tx.remove::<Vps>(v.id)?;
    }
    Ok(())
}

fn vps_config(v: &VpsSetup, known: &[Stored<Vps>]) -> Option<Vps> {
    let iface = |text: &str| Iface::try_from(text.to_owned()).ok();
    let trusted = v.ssh_host_key.as_deref().and_then(host_key);
    let kept =
        known.iter().find(|k| k.id == v.id && k.config.host.as_str() == v.host).and_then(|k| k.config.host_key.clone());
    Some(Vps {
        name: name(&v.name, "VPS"),
        host: v.host.clone().try_into().ok()?,
        port: PortNumber::new(v.ssh_port)?,
        user: v.ssh_user.clone().try_into().ok()?,
        host_key: trusted.or(kept),
        address: v.wg_address.clone(),
        gateway: v.gw_ip.as_deref().and_then(|ip| ip.parse().ok()),
        public: iface(&v.pub_iface),
        wg: iface(&v.wg_iface),
        wg_key: v.wg_public_key.clone().and_then(|k| k.try_into().ok()),
        wg_port: PortNumber::new(v.wg_listen_port),
        host_wg: iface(&v.gw_iface),
        host_lan: iface(&v.lan_iface),
    })
}

/// Copia o WG Manager, mantendo os ids: as regras dele se chamam `wgm:<id>`, as nossas `pxh:<id>`.
fn import(tx: &Tx<'_>, setup: &LegacySetup, base: &FsPath, known: &[Stored<Vps>]) -> crate::store::Result<()> {
    for v in &setup.vps {
        let Some(config) = vps_config(v, known) else {
            tracing::warn!(id = v.id, "VPS do WG Manager com dados inválidos ficou de fora");
            continue;
        };
        tx.add(Some(v.id), &config)?;
        if let Some(path) = &v.ssh_key_path {
            match read_ssh_key(base, FsPath::new(path)) {
                Ok(key) => tx.set_secret(SecretOf::SshKey(v.id), &Secret::new(key.expose()))?,
                Err(error) => tracing::warn!(id = v.id, ?error, "chave SSH do WG Manager ilegível"),
            }
        }
        if let Some(key) = &v.wg_private_key {
            tx.set_secret(SecretOf::VpsWireguard(v.id), &Secret::new(key.expose()))?;
        }
    }
    let imported: Vec<i64> = tx.list::<Vps>()?.iter().map(|v| v.id).collect();
    for g in &setup.guests {
        let (Some(vps), Some(key), Some(address)) = (g.vps_id, g.wg_public_key.clone(), g.wg_address.clone()) else {
            continue;
        };
        let Ok(key) = key.try_into() else { continue };
        if !imported.contains(&vps) {
            continue;
        }
        let address = if address.contains('/') { address } else { format!("{address}/32") };
        let peer = Peer {
            vps,
            key,
            name: g.name.as_deref().map(|n| name(n, "CT")),
            address,
            role: PeerRole::Guest { vmid: g.vmid },
        };
        let id = tx.add(None, &peer)?;
        if let Some(private) = &g.wg_private_key {
            tx.set_secret(SecretOf::PeerWireguard(id), &Secret::new(private.expose()))?;
        }
    }
    for r in &setup.rules {
        let (Some(vps), Some(protocol), Some(port), Some(target_port)) =
            (r.vps_id, protocol_of(&r.protocols), PortNumber::new(r.port), PortNumber::new(r.target_port))
        else {
            continue;
        };
        let Some(address) = r.target_ip.as_deref().and_then(|ip| ip.parse::<Ipv4Addr>().ok()) else { continue };
        if !imported.contains(&vps) {
            continue;
        }
        let target = r.vmid.map_or(Target::Address { ip: address }, |vmid| Target::Guest { vmid });
        let path = match r.mode {
            Mode::Direct => network::Path::Direct,
            Mode::Host => network::Path::Host,
        };
        let description = r.description.as_deref().filter(|d| !d.trim().is_empty()).map(|d| name(d, "-"));
        let forward = Forward {
            vps,
            port,
            protocol,
            target,
            target_port,
            path,
            path_fixed: true,
            description,
            enabled: r.enabled,
            address,
        };
        tx.add(Some(r.id), &forward)?;
    }
    // Contas que ficaram, criadas no ProxHaven, servem para os túneis do WG Manager da mesma conta.
    let mut accounts: Vec<(String, i64)> =
        tx.list::<Account>()?.into_iter().map(|a| (a.config.account, a.id)).collect();
    for c in setup.credentials.iter().filter(|c| c.provider.eq_ignore_ascii_case("cloudflare")) {
        let (Some(account), Some(token)) = (&c.account_id, &c.api_token) else { continue };
        if accounts.iter().any(|(a, _)| a == account) {
            continue;
        }
        let id = tx.add(None, &Account { name: name(&c.name, "Cloudflare"), account: account.clone() })?;
        tx.set_secret(SecretOf::AccountToken(id), &Secret::new(token.expose()))?;
        accounts.push((account.clone(), id));
    }
    let mut imported: Vec<(i64, i64)> = Vec::new();
    for t in &setup.tunnels {
        let Some(tunnel) = &t.tunnel_id else { continue };
        let account = match accounts.iter().find(|(a, _)| Some(a) == t.account_id.as_ref()) {
            Some((_, id)) => *id,
            None => {
                let (Some(account), Some(token)) = (&t.account_id, &t.api_token) else { continue };
                let id = tx.add(None, &Account { name: name(&t.name, "Cloudflare"), account: account.clone() })?;
                tx.set_secret(SecretOf::AccountToken(id), &Secret::new(token.expose()))?;
                accounts.push((account.clone(), id));
                id
            }
        };
        let vmid = t.guest_id.and_then(|g| setup.guests.iter().find(|x| x.id == g)).map(|g| g.vmid);
        let place = vmid.map_or(TunnelPlace::Unknown, |vmid| TunnelPlace::Guest { vmid });
        // Mantém o número do WG Manager, a menos que um túnel criado no ProxHaven já o use.
        let free = tx.get::<Tunnel>(t.id)?.is_none();
        let id =
            tx.add(free.then_some(t.id), &Tunnel { account, tunnel: tunnel.clone(), name: t.name.clone(), place })?;
        if let Some(token) = &t.token {
            tx.set_secret(SecretOf::TunnelToken(id), &Secret::new(token.expose()))?;
        }
        imported.push((t.id, id));
    }
    for r in &setup.routes {
        let Some((_, tunnel)) = imported.iter().find(|(legacy, _)| *legacy == r.tunnel_id) else { continue };
        tx.add(None, &Route { tunnel: *tunnel, host: host_of(&r.public_url), service: r.service.clone() })?;
    }
    Ok(())
}

fn vps_findings(
    vps: &Stored<Vps>,
    state: &State,
    peers: &[Stored<Peer>],
    forwards: &[Stored<Forward>],
) -> Vec<Finding> {
    let mut found = Vec::new();
    let place = Some(Place::Vps { id: vps.id });
    let own: Vec<_> = forwards.iter().filter(|f| f.config.vps == vps.id).collect();
    if let (Some(rules), Some(public), Some(wg)) = (state.rules.as_deref(), &vps.config.public, &vps.config.wg) {
        let list: Vec<_> = own.iter().map(|f| rule(f)).collect();
        let expected =
            vps_chains(&list, &VpsNet { public: public.clone(), wg: wg.clone(), gateway: vps.config.gateway });
        let legacy = Snapshot::parse_as(rules, Owner::Legacy);
        for f in own.iter().filter(|f| !f.config.enabled) {
            if legacy.state_of(&expected, f.id, false) == RuleState::Partial {
                let what = FindingKind::DisabledButActive { port: f.config.port.get(), protocol: f.config.protocol };
                found.push(finding(
                    format!("vps:{}:disabled:{}", vps.id, f.id),
                    what,
                    place,
                    None,
                    &[Choice::RemoveLater, Choice::Import],
                ));
            }
        }
        for r in Snapshot::parse(rules).foreign() {
            let protocol = proto_of(r.protocol);
            let Some(first) = r.ports.first() else { continue };
            let id = format!("vps:{}:rule:{}", vps.id, r.line);
            let hidden = own.iter().find(|f| f.config.enabled && r.covers(f.config.port, f.config.protocol));
            let line = Some(r.line.clone());
            if let Some(f) = hidden {
                let what = FindingKind::HiddenOldRule { port: f.config.port.get(), protocol, target: r.target.clone() };
                found.push(finding(id, what, place, line, &[Choice::Leave, Choice::RemoveLater]));
            } else {
                let single = r.ports.len() == 1 && first.start() == first.end();
                let what = FindingKind::NotRegistered { port: *first.start(), protocol, target: r.target.clone() };
                let choices: &[Choice] = if single {
                    &[Choice::Leave, Choice::Import, Choice::RemoveLater]
                } else {
                    &[Choice::Leave, Choice::RemoveLater]
                };
                found.push(finding(id, what, place, line, choices));
            }
        }
    }
    let dump = state.wireguard.as_deref().map(parse_dump).unwrap_or_default();
    let wg = vps.config.wg.as_ref().map(|w| w.as_str());
    for p in dump.iter().filter(|i| Some(i.name.as_str()) == wg).flat_map(|i| &i.peers) {
        let known =
            peers.iter().any(|k| k.config.vps == vps.id && k.config.key == p.key && k.config.role == PeerRole::Host);
        if p.last_seen.is_none() && !known {
            let address = p.allowed.first().map(ToString::to_string).unwrap_or_default();
            let what = FindingKind::NeverConnectedPeer { address };
            found.push(finding(
                format!("vps:{}:peer:{}", vps.id, p.key),
                what,
                place,
                Some(p.key.to_string()),
                &[Choice::Leave, Choice::RemoveLater],
            ));
        }
    }
    found
}

fn host_findings(all_vps: &[Stored<Vps>], forwards: &[Stored<Forward>], host: &State) -> Vec<Finding> {
    let mut found = Vec::new();
    let Some(rules) = host.rules.as_deref() else { return found };
    let list = host_rules(all_vps, forwards);
    let expected = host_chains(&list);
    let legacy = Snapshot::parse_as(rules, Owner::Legacy);
    for (f, _) in list.iter().filter(|(f, _)| !f.enabled) {
        if legacy.state_of(&expected, f.id, false) == RuleState::Partial {
            let what = FindingKind::DisabledButActive { port: f.port.get(), protocol: f.protocol };
            found.push(finding(
                format!("host:disabled:{}", f.id),
                what,
                Some(Place::Host),
                None,
                &[Choice::RemoveLater, Choice::Import],
            ));
        }
    }
    let tunnels: Vec<&str> = all_vps.iter().filter_map(|v| v.config.host_wg.as_ref().map(|w| w.as_str())).collect();
    for r in Snapshot::parse(rules).foreign().iter().filter(|r| r.iface.as_deref().is_none_or(|i| tunnels.contains(&i)))
    {
        let Some(first) = r.ports.first() else { continue };
        let what = FindingKind::NotRegistered {
            port: *first.start(),
            protocol: proto_of(r.protocol),
            target: r.target.clone(),
        };
        // No servidor só sai ou fica: trazer para o painel desviaria portas que a VPS atende.
        found.push(finding(
            format!("host:rule:{}", r.line),
            what,
            Some(Place::Host),
            Some(r.line.clone()),
            &[Choice::Leave, Choice::RemoveLater],
        ));
    }
    found
}

fn setup_findings(setup: &LegacySetup) -> Vec<Finding> {
    let mut found = Vec::new();
    if setup.sites > 0 {
        found.push(finding(
            "sites".into(),
            FindingKind::SitesNotSupported { count: setup.sites },
            None,
            None,
            &[Choice::Accept],
        ));
    }
    for t in &setup.tunnels {
        if t.tunnel_id.is_none() {
            found.push(finding(
                format!("tunnel:unknown:{}", t.id),
                FindingKind::UnknownTunnel { tunnel: t.name.clone() },
                None,
                None,
                &[Choice::Accept],
            ));
        } else if t.guest_id.is_none() {
            found.push(finding(
                format!("tunnel:guest:{}", t.id),
                FindingKind::TunnelWithoutGuest { name: t.name.clone() },
                None,
                None,
                &[Choice::Accept],
            ));
        }
    }
    for r in setup.routes.iter().filter(|r| !setup.tunnels.iter().any(|t| t.id == r.tunnel_id)) {
        let what = FindingKind::RouteWithoutTunnel { host: host_of(&r.public_url) };
        found.push(finding(format!("route:{}", r.id), what, None, None, &[Choice::Accept]));
    }
    found
}
