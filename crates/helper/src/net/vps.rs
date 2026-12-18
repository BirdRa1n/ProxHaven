//! VPS e WireGuard: cadastrar, confirmar a identidade, instalar, ligar ao servidor e participantes.

use std::net::Ipv4Addr;
use std::time::Duration;

use ipnet::Ipv4Net;
use network::machine::{addresses, default_route, listeners};
use network::wg::{PeerConf, PrivateKey, add_peer, free_address, free_subnet, parse_dump, remove_peer};
use network::{Hostname, Iface, Name, PortNumber, Proto, User, WgKey};
use protocol::network::{NetErrorCode, PeerRole, SecretText, VpsState};
use pve_client::Secret;
use zeroize::Zeroizing;

use super::ports::subnet;
use super::{APPLY_LIMIT, Net, Outcome, READ_LIMIT, Refusal, now};
use crate::run::{RunError, Runner, Script, State, fingerprint};
use crate::store::{Forward, Peer, SecretOf, Stored, Vps, VpsSeen};

const WG_PORT: u16 = 51820;
const KEEPALIVE: &str = "PersistentKeepalive = 25";

fn iface(name: String) -> Iface {
    // Nomes montados aqui sempre são válidos.
    Iface::try_from(name).unwrap_or_else(|_| unreachable!())
}

/// Primeiro `wgN` que não está em uso.
fn free_iface(taken: &[String]) -> Iface {
    let name = (0..).map(|n| format!("wg{n}")).find(|name| !taken.contains(name)).unwrap_or_default();
    iface(name)
}

fn peer_net(address: &str) -> Option<Ipv4Net> {
    let ip: Ipv4Addr = address.split('/').next()?.parse().ok()?;
    Ipv4Net::new(ip, 32).ok()
}

fn not_ready() -> Refusal {
    Refusal::with(NetErrorCode::Failed, "vps_not_ready")
}

/// Configuração de um participante que só fala com a VPS.
fn client_conf(private: &PrivateKey, address: Ipv4Addr, vps: &Vps, net: Ipv4Net) -> Option<Secret> {
    let (key, port) = (vps.wg_key.as_ref()?, vps.wg_port?);
    let private = private.expose();
    let text = format!(
        "[Interface]\nPrivateKey = {}\nAddress = {address}/{}\n\n[Peer]\n# {}\nPublicKey = {key}\nEndpoint = {}:{port}\nAllowedIPs = {net}\n{KEEPALIVE}\n",
        private.as_str(),
        net.prefix_len(),
        vps.name,
        vps.host,
    );
    Some(Secret::new(text))
}

impl Net {
    fn get_vps(&self, id: i64) -> Outcome<Stored<Vps>> {
        self.store.read(|v| v.get::<Vps>(id))?.ok_or(Refusal::new(NetErrorCode::NotFound))
    }

    async fn read_conf(runner: &dyn Runner, wg: &Iface) -> Outcome<Zeroizing<String>> {
        let output = runner.run(&Script::ReadWireguard(wg.clone()), READ_LIMIT).await?;
        Ok(Zeroizing::new(output.stdout))
    }

    async fn write_conf(runner: &dyn Runner, wg: &Iface, text: &str) -> Outcome<()> {
        runner.run(&Script::WriteWireguard { iface: wg.clone(), text: Secret::new(text) }, APPLY_LIMIT).await?;
        Ok(())
    }

    pub(super) async fn add_vps(
        &self,
        expected: u64,
        name: Name,
        host: Hostname,
        port: PortNumber,
        user: User,
        key: SecretText,
    ) -> Outcome<()> {
        let key = Secret::new(key.0);
        if !key.expose().trim_start().starts_with("-----BEGIN") {
            return Err(Refusal::with(NetErrorCode::Denied, "key_format"));
        }
        let config = Vps {
            name,
            host,
            port,
            user,
            host_key: None,
            address: None,
            gateway: None,
            public: None,
            wg: None,
            wg_key: None,
            wg_port: None,
            host_wg: None,
            host_lan: None,
        };
        let id = self.store.change(expected, |tx| {
            let id = tx.add(None, &config)?;
            tx.set_secret(SecretOf::SshKey(id), &key)?;
            Ok(id)
        })?;
        // Só lê a identidade apresentada: nada roda na VPS antes de o usuário confirmar.
        let vps = self.get_vps(id)?;
        let mut seen = VpsSeen { checked_at: Some(now()), ..VpsSeen::default() };
        match self.vps_runner(&vps)?.run(&Script::ReadState, READ_LIMIT).await {
            Err(RunError::HostKeyUnknown { key }) => seen.host_key = Some(key),
            Err(RunError::Denied) => seen.state = VpsState::Denied,
            _ => seen.state = VpsState::NoAnswer,
        }
        self.store.saw::<Vps>(id, &seen)?;
        Ok(())
    }

    pub(super) async fn trust_host_key(&self, expected: u64, id: i64, key: String) -> Outcome<()> {
        let mut vps = self.get_vps(id)?;
        // O usuário confirma a impressão que viu; o que se guarda é a identidade inteira.
        let Some(seen) = vps.seen.host_key.clone().filter(|seen| fingerprint(seen).as_ref() == Some(&key)) else {
            return Err(Refusal::new(NetErrorCode::ConfirmationMismatch));
        };
        let changed = vps.config.host_key.replace(seen).is_some();
        // Uma VPS reinstalada perdeu o túnel: o cadastro antigo não vale para ela.
        if changed && let Some(known) = &vps.config.wg_key {
            let state = Self::read_state(self.vps_runner(&vps)?.as_ref()).await?;
            let interfaces = state.wireguard.as_deref().map(parse_dump).unwrap_or_default();
            if !interfaces.iter().any(|i| i.key == *known) {
                return Err(Refusal::with(NetErrorCode::Failed, "vps_reinstalled"));
            }
        }
        self.detect(expected, vps).await
    }

    pub(super) async fn detect_vps(&self, expected: u64, id: i64) -> Outcome<()> {
        let vps = self.get_vps(id)?;
        if vps.config.host_key.is_none() {
            return Err(Refusal::new(NetErrorCode::HostKeyUnknown));
        }
        self.detect(expected, vps).await
    }

    /// Descobre como a VPS está montada e se o servidor já fala com ela.
    async fn detect(&self, expected: u64, mut vps: Stored<Vps>) -> Outcome<()> {
        let state = Self::read_state(self.vps_runner(&vps)?.as_ref()).await?;
        let host = Self::read_state(self.machines.host().as_ref()).await?;
        let c = &mut vps.config;
        c.public = default_route(&state.default_route).map(|r| r.iface);
        let interfaces = state.wireguard.as_deref().map(parse_dump).unwrap_or_default();
        let wg = match &c.wg {
            Some(name) => interfaces.iter().find(|i| i.name == name.as_str()),
            None => interfaces.first(),
        };
        let mut host_peer = None;
        match wg {
            None => (c.wg, c.address, c.wg_key, c.wg_port) = (None, None, None, None),
            Some(wg) => {
                let name = iface(wg.name.clone());
                let found = addresses(&state.addresses).into_iter().find(|(i, _)| *i == name);
                c.address = found.map(|(_, net)| net.to_string());
                c.wg_key = Some(wg.key.clone());
                c.wg_port = PortNumber::new(wg.port);
                c.wg = Some(name);
                let host_ifaces = host.wireguard.as_deref().map(parse_dump).unwrap_or_default();
                let linked = host_ifaces.iter().find(|i| i.peers.iter().any(|p| p.key == wg.key));
                match linked {
                    Some(link) => {
                        let name = iface(link.name.clone());
                        let gateway = addresses(&host.addresses).into_iter().find(|(i, _)| *i == name);
                        c.gateway = gateway.map(|(_, net)| net.addr());
                        c.host_wg = Some(name);
                        c.host_lan = default_route(&host.default_route).map(|r| r.iface);
                        host_peer = c.gateway.map(|ip| (link.key.clone(), ip));
                    }
                    None => (c.gateway, c.host_wg) = (None, None),
                }
            }
        }
        let seen_state = match (&c.wg, c.gateway) {
            (None, _) => VpsState::NoWireguard,
            (Some(_), None) => VpsState::NotConnected,
            (Some(_), Some(_)) => VpsState::Ready,
        };
        let peers = self.store.read(|v| v.list::<Peer>())?;
        self.store.change(expected, |tx| {
            tx.update(vps.id, &vps.config)?;
            if let Some((key, ip)) = &host_peer {
                let known = peers.iter().any(|p| p.config.vps == vps.id && p.config.key == *key);
                if !known {
                    let peer = Peer {
                        vps: vps.id,
                        key: key.clone(),
                        name: None,
                        address: format!("{ip}/32"),
                        role: PeerRole::Host,
                    };
                    tx.add(None, &peer)?;
                }
            }
            Ok(())
        })?;
        let seen = VpsSeen { state: seen_state, checked_at: Some(now()), ..VpsSeen::default() };
        self.store.saw::<Vps>(vps.id, &seen)?;
        Ok(())
    }

    pub(super) async fn install_wireguard(&self, expected: u64, id: i64) -> Outcome<()> {
        self.editable()?;
        let mut vps = self.get_vps(id)?;
        if vps.config.wg.is_some() {
            return Err(Refusal::with(NetErrorCode::Failed, "already_installed"));
        }
        let runner = self.vps_runner(&vps)?;
        let state = Self::read_state(runner.as_ref()).await?;
        let host = Self::read_state(self.machines.host().as_ref()).await?;
        let others = self.store.read(|v| v.list::<Vps>())?;
        let mut taken: Vec<Ipv4Net> = addresses(&state.addresses).into_iter().map(|(_, n)| n).collect();
        taken.extend(addresses(&host.addresses).into_iter().map(|(_, n)| n));
        taken.extend(others.iter().filter_map(|v| subnet(&v.config)));
        let net = free_subnet(&taken).ok_or(Refusal::with(NetErrorCode::Failed, "no_subnet"))?;
        let server = Ipv4Net::new(net.hosts().next().unwrap_or(net.addr()), 24).map_err(|_| not_ready())?;
        let names: Vec<String> = addresses(&state.addresses).into_iter().map(|(i, _)| i.as_str().to_owned()).collect();
        let wg = free_iface(&names);
        let used: Vec<u16> =
            listeners(&state.sockets).into_iter().filter(|l| l.protocol == Proto::Udp).map(|l| l.port).collect();
        let port = (WG_PORT..).find(|p| !used.contains(p)).and_then(PortNumber::new).ok_or_else(not_ready)?;
        let private = PrivateKey::random();
        let text = format!(
            "[Interface]\nAddress = {server}\nListenPort = {port}\nPrivateKey = {}\n",
            private.expose().as_str()
        );
        let script = Script::InstallWireguard { iface: wg.clone(), text: Secret::new(text), port: Some(port) };
        runner.run(&script, Duration::from_secs(170)).await?;

        let c = &mut vps.config;
        (c.wg, c.address, c.wg_key, c.wg_port) =
            (Some(wg), Some(server.to_string()), Some(private.public()), Some(port));
        c.public = default_route(&state.default_route).map(|r| r.iface);
        self.store.change(expected, |tx| {
            tx.update(id, &vps.config)?;
            tx.set_secret(SecretOf::VpsWireguard(id), &Secret::new(private.expose().as_str()))
        })?;
        self.store.saw::<Vps>(
            id,
            &VpsSeen { state: VpsState::NotConnected, checked_at: Some(now()), ..VpsSeen::default() },
        )?;
        Ok(())
    }

    pub(super) async fn connect_host(&self, expected: u64, id: i64) -> Outcome<()> {
        self.editable()?;
        let mut vps = self.get_vps(id)?;
        let c = vps.config.clone();
        let (Some(wg), Some(net), Some(vps_key), Some(port)) = (c.wg.clone(), subnet(&c), c.wg_key.clone(), c.wg_port)
        else {
            return Err(not_ready());
        };
        if c.gateway.is_some() {
            return Err(Refusal::with(NetErrorCode::Failed, "already_connected"));
        }
        let remote = self.vps_runner(&vps)?;
        let state = Self::read_state(remote.as_ref()).await?;
        let host = self.machines.host();
        let host_state = Self::read_state(host.as_ref()).await?;
        let (all_vps, peers) = self.store.read(|v| Ok((v.list::<Vps>()?, v.list::<Peer>()?)))?;

        let mut used: Vec<Ipv4Net> =
            peers.iter().filter(|p| p.config.vps == id).filter_map(|p| peer_net(&p.config.address)).collect();
        for i in state.wireguard.as_deref().map(parse_dump).unwrap_or_default() {
            used.extend(i.peers.iter().flat_map(|p| p.allowed.iter().copied()));
        }
        let server = c.address.as_deref().and_then(|a| a.parse::<Ipv4Net>().ok()).ok_or_else(not_ready)?;
        let gateway = free_address(&used, server).ok_or(Refusal::with(NetErrorCode::Failed, "no_address"))?;
        let mut names: Vec<String> =
            addresses(&host_state.addresses).into_iter().map(|(i, _)| i.as_str().to_owned()).collect();
        names.extend(host_state.wireguard.as_deref().map(parse_dump).unwrap_or_default().into_iter().map(|i| i.name));
        names.extend(all_vps.iter().filter_map(|v| v.config.host_wg.as_ref().map(|w| w.as_str().to_owned())));
        let host_wg = free_iface(&names);
        let lan = default_route(&host_state.default_route).map(|r| r.iface).ok_or_else(not_ready)?;

        let private = PrivateKey::random();
        let text = format!(
            "[Interface]\nPrivateKey = {}\nAddress = {gateway}\n\n[Peer]\n# {}\nPublicKey = {vps_key}\nEndpoint = {}:{port}\nAllowedIPs = {net}\n{KEEPALIVE}\n",
            private.expose().as_str(),
            c.name,
            c.host,
        );
        let install = Script::InstallWireguard { iface: host_wg.clone(), text: Secret::new(text), port: None };
        host.run(&install, Duration::from_secs(120)).await?;

        let peer = PeerConf {
            key: private.public(),
            name: Name::try_from("ProxHaven".to_owned()).ok(),
            address: gateway.addr(),
        };
        let updated = match Self::read_conf(remote.as_ref(), &wg).await {
            Ok(conf) => Self::write_conf(remote.as_ref(), &wg, &add_peer(&conf, &peer)).await,
            Err(refusal) => Err(refusal),
        };
        if let Err(refusal) = updated {
            if let Err(undo) = host.run(&Script::RemoveWireguard(host_wg), APPLY_LIMIT).await {
                tracing::error!(%undo, "não foi possível desfazer o túnel no servidor");
            }
            return Err(refusal);
        }
        let _ = host.run(&Script::Kick(server.addr()), READ_LIMIT).await;

        let v = &mut vps.config;
        (v.gateway, v.host_wg, v.host_lan) = (Some(gateway.addr()), Some(host_wg), Some(lan));
        self.store.change(expected, |tx| {
            tx.update(id, &vps.config)?;
            tx.set_secret(SecretOf::HostWireguard(id), &Secret::new(private.expose().as_str()))?;
            let role = PeerRole::Host;
            tx.add(
                None,
                &Peer { vps: id, key: private.public(), name: None, address: format!("{}/32", gateway.addr()), role },
            )?;
            Ok(())
        })?;
        self.store
            .saw::<Vps>(id, &VpsSeen { state: VpsState::Ready, checked_at: Some(now()), ..VpsSeen::default() })?;
        Ok(())
    }

    pub(super) async fn remove_vps(&self, expected: u64, id: i64, mut confirmed: Vec<i64>) -> Outcome<()> {
        self.editable()?;
        let vps = self.get_vps(id)?;
        let (all_vps, peers, forwards) =
            self.store.read(|v| Ok((v.list::<Vps>()?, v.list::<Peer>()?, v.list::<Forward>()?)))?;
        let mut own: Vec<i64> =
            forwards.iter().filter(|f| f.config.vps == id && f.config.enabled).map(|f| f.id).collect();
        own.sort_unstable();
        confirmed.sort_unstable();
        if own != confirmed {
            return Err(Refusal::new(NetErrorCode::ConfirmationMismatch));
        }
        let rest: Vec<_> = forwards.iter().filter(|f| f.config.vps != id).cloned().collect();
        let others: Vec<_> = all_vps.iter().filter(|v| v.id != id).cloned().collect();

        // A VPS pode já não existir: tira o que der, sem impedir a remoção.
        if vps.config.host_key.is_some()
            && let Ok(runner) = self.vps_runner(&vps)
        {
            if let Ok(machine) = self.machine(runner.clone()).await
                && vps.config.wg.is_some()
                && let Err(refusal) = Self::push_vps(&machine, &vps, &[]).await
            {
                tracing::warn!(?refusal, "regras da VPS removida ficaram na VPS");
            }
            let host_key = peers.iter().find(|p| p.config.vps == id && p.config.role == PeerRole::Host);
            if let (Some(wg), Some(peer)) = (&vps.config.wg, host_key)
                && let Ok(conf) = Self::read_conf(runner.as_ref(), wg).await
            {
                let _ = Self::write_conf(runner.as_ref(), wg, &remove_peer(&conf, &peer.config.key)).await;
            }
        }
        let host = self.machine(self.machines.host()).await?;
        Self::push_host(&host, &others, &rest).await?;
        if let Some(wg) = &vps.config.host_wg
            && !others.iter().any(|v| v.config.host_wg.as_ref() == Some(wg))
        {
            host.runner.run(&Script::RemoveWireguard(wg.clone()), APPLY_LIMIT).await?;
        }
        self.store.change(expected, |tx| {
            for f in forwards.iter().filter(|f| f.config.vps == id) {
                tx.remove::<Forward>(f.id)?;
            }
            for p in peers.iter().filter(|p| p.config.vps == id) {
                tx.remove::<Peer>(p.id)?;
            }
            tx.remove::<Vps>(id)
        })?;
        Ok(())
    }

    /// Novo participante, como um celular. A chave privada só aparece nesta resposta.
    pub(super) async fn add_device(&self, expected: u64, id: i64, name: Name) -> Outcome<Secret> {
        self.editable()?;
        let vps = self.get_vps(id)?;
        let (wg, net) = (vps.config.wg.clone().ok_or_else(not_ready)?, subnet(&vps.config).ok_or_else(not_ready)?);
        let server = vps.config.address.as_deref().and_then(|a| a.parse::<Ipv4Net>().ok()).ok_or_else(not_ready)?;
        let runner = self.vps_runner(&vps)?;
        let state = Self::read_state(runner.as_ref()).await?;
        let address = self.free_peer_address(id, &state, server)?;
        let private = PrivateKey::random();
        let text = client_conf(&private, address, &vps.config, net).ok_or_else(not_ready)?;
        let conf = Self::read_conf(runner.as_ref(), &wg).await?;
        let peer = PeerConf { key: private.public(), name: Some(name.clone()), address };
        Self::write_conf(runner.as_ref(), &wg, &add_peer(&conf, &peer)).await?;
        let stored = Peer {
            vps: id,
            key: private.public(),
            name: Some(name),
            address: format!("{address}/32"),
            role: PeerRole::Device,
        };
        self.store.change(expected, |tx| tx.add(None, &stored).map(|_| ()))?;
        Ok(text)
    }

    /// Endereço livre no túnel, contando os participantes cadastrados e os vistos na VPS.
    pub(super) fn free_peer_address(&self, id: i64, state: &State, server: Ipv4Net) -> Outcome<Ipv4Addr> {
        let peers = self.store.read(|v| v.list::<Peer>())?;
        let mut used: Vec<Ipv4Net> =
            peers.iter().filter(|p| p.config.vps == id).filter_map(|p| peer_net(&p.config.address)).collect();
        for i in state.wireguard.as_deref().map(parse_dump).unwrap_or_default() {
            used.extend(i.peers.iter().flat_map(|p| p.allowed.iter().copied()));
        }
        free_address(&used, server).map(|n| n.addr()).ok_or(Refusal::with(NetErrorCode::Failed, "no_address"))
    }

    pub(super) async fn remove_peer(&self, expected: u64, id: i64, key: WgKey) -> Outcome<()> {
        self.editable()?;
        let vps = self.get_vps(id)?;
        let wg = vps.config.wg.clone().ok_or_else(not_ready)?;
        let stored =
            self.store.read(|v| v.list::<Peer>())?.into_iter().find(|p| p.config.vps == id && p.config.key == key);
        if stored.as_ref().is_some_and(|p| p.config.role == PeerRole::Host) {
            return Err(Refusal::with(NetErrorCode::InvalidTarget, "host"));
        }
        let runner = self.vps_runner(&vps)?;
        let conf = Self::read_conf(runner.as_ref(), &wg).await?;
        let without = Zeroizing::new(remove_peer(&conf, &key));
        if *without == *conf && stored.is_none() {
            return Err(Refusal::new(NetErrorCode::NotFound));
        }
        if *without != *conf {
            Self::write_conf(runner.as_ref(), &wg, &without).await?;
        }
        self.store.change(expected, |tx| match &stored {
            Some(p) => tx.remove::<Peer>(p.id),
            None => Ok(()),
        })?;
        Ok(())
    }

    /// Troca a chave do servidor no túnel com a VPS. Se não houver contato com a nova, volta à anterior.
    pub(super) async fn rotate_keys(&self, expected: u64, id: i64) -> Outcome<()> {
        self.editable()?;
        let vps = self.get_vps(id)?;
        let c = &vps.config;
        let (Some(wg), Some(host_wg), Some(gateway), Some(server)) =
            (c.wg.clone(), c.host_wg.clone(), c.gateway, c.address.as_deref().and_then(|a| a.parse::<Ipv4Net>().ok()))
        else {
            return Err(not_ready());
        };
        let old = self
            .store
            .read(|v| v.list::<Peer>())?
            .into_iter()
            .find(|p| p.config.vps == id && p.config.role == PeerRole::Host)
            .ok_or_else(not_ready)?;
        let (remote, host) = (self.vps_runner(&vps)?, self.machines.host());
        let vps_conf = Self::read_conf(remote.as_ref(), &wg).await?;
        let host_conf = Self::read_conf(host.as_ref(), &host_wg).await?;
        let private = PrivateKey::random();
        let new_host: String = host_conf
            .lines()
            .map(|line| match line.split_once('=') {
                Some((name, _)) if name.trim() == "PrivateKey" => {
                    format!("PrivateKey = {}\n", private.expose().as_str())
                }
                _ => format!("{line}\n"),
            })
            .collect();
        let new_host = Zeroizing::new(new_host);
        let peer =
            PeerConf { key: private.public(), name: Name::try_from("ProxHaven".to_owned()).ok(), address: gateway };
        let new_vps = Zeroizing::new(add_peer(&remove_peer(&vps_conf, &old.config.key), &peer));

        let started = now();
        Self::write_conf(remote.as_ref(), &wg, &new_vps).await?;
        let applied = Self::write_conf(host.as_ref(), &host_wg, &new_host).await;
        let linked = match applied {
            Ok(()) => {
                self.handshake(remote.as_ref(), host.as_ref(), &wg, &private.public(), server.addr(), started).await
            }
            Err(_) => false,
        };
        if !linked {
            let _ = Self::write_conf(host.as_ref(), &host_wg, &host_conf).await;
            let _ = Self::write_conf(remote.as_ref(), &wg, &vps_conf).await;
            return Err(applied.err().unwrap_or(Refusal::with(NetErrorCode::Failed, "no_handshake")));
        }
        self.store.change(expected, |tx| {
            tx.set_secret(SecretOf::HostWireguard(id), &Secret::new(private.expose().as_str()))?;
            tx.update(old.id, &Peer { key: private.public(), ..old.config.clone() })
        })?;
        Ok(())
    }

    /// Espera o primeiro contato da nova chave, cutucando o túnel.
    async fn handshake(
        &self,
        remote: &dyn Runner,
        host: &dyn Runner,
        wg: &Iface,
        key: &WgKey,
        vps_ip: Ipv4Addr,
        since: i64,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + self.handshake_wait;
        loop {
            let _ = host.run(&Script::Kick(vps_ip), READ_LIMIT).await;
            if let Ok(state) = Self::read_state(remote).await {
                let interfaces = state.wireguard.as_deref().map(parse_dump).unwrap_or_default();
                let found =
                    interfaces.iter().filter(|i| i.name == wg.as_str()).flat_map(|i| &i.peers).find(|p| p.key == *key);
                if found.and_then(|p| p.last_seen).is_some_and(|at| at >= since) {
                    return true;
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
}
