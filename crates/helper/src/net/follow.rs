//! Portas para containers da rede local seguem o endereço deles quando o roteador entrega outro.

use std::collections::HashSet;

use network::Path;
use network::follow::{Decision, FollowIssue, GuestNet, Lan, decide, parse_neighbors, sightings};
use network::machine::{addresses, default_route};
use protocol::network::{NetIssue, PlaceState, Target};

use super::{Net, READ_LIMIT};
use crate::run::Script;
use crate::store::{Forward, Vps};

impl Net {
    /// Uma leitura. Um endereço novo só vale depois de visto duas vezes seguidas.
    pub(super) async fn follow(&self) {
        let Ok(view) = self.view() else { return };
        // Durante o teste de uma máquina da troca, nada além dela mexe nas regras.
        let trying = view.takeover.places.iter().any(|p| matches!(p.state, PlaceState::Trying { .. }));
        if !view.editable || trying {
            return;
        }
        let _turn = self.queue.lock().await;
        let Ok((all_vps, forwards)) = self.store.read(|v| Ok((v.list::<Vps>()?, v.list::<Forward>()?))) else { return };
        let followed: Vec<_> = forwards
            .iter()
            .filter(|f| f.config.path == Path::Host && matches!(f.config.target, Target::Guest { .. }))
            .collect();
        {
            let ids: HashSet<i64> = followed.iter().map(|f| f.id).collect();
            let mut live = self.live();
            live.follow.retain(|id, _| ids.contains(id));
            live.pending.retain(|id, _| ids.contains(id));
        }
        if followed.is_empty() {
            return;
        }
        let host = self.machines.host();
        let addresses_now: HashSet<_> = followed.iter().map(|f| f.config.address).collect();
        for ip in addresses_now {
            // Refresca a tabela de vizinhos para o endereço atual.
            let _ = host.run(&Script::Kick(ip), READ_LIMIT).await;
        }
        let Ok(state) = Self::read_state(host.as_ref()).await else { return };
        let guests: Vec<GuestNet> =
            self.machines.guest_confs().iter().map(|(vmid, conf)| GuestNet::parse(*vmid, conf)).collect();
        let seen = sightings(&guests, &parse_neighbors(&state.neighbors));
        let router = default_route(&state.default_route).and_then(|r| r.via);
        let lans = addresses(&state.addresses);

        let mut moves = Vec::new();
        for f in &followed {
            let Target::Guest { vmid } = f.config.target else { continue };
            let lan_iface = all_vps.iter().find(|v| v.id == f.config.vps).and_then(|v| v.config.host_lan.clone());
            let Some((_, server)) = lans.iter().find(|(i, _)| Some(i) == lan_iface.as_ref()) else { continue };
            let lan = Lan { server: *server, router };
            let last = self.live().pending.get(&f.id).copied();
            let mut live = self.live();
            match decide(f.config.address, vmid, &seen, last, &lan) {
                Decision::Keep => {
                    live.follow.remove(&f.id);
                    live.pending.remove(&f.id);
                }
                Decision::Wait(ip) => {
                    live.pending.insert(f.id, ip);
                }
                Decision::Move(ip) => moves.push((f.id, ip)),
                Decision::Warn(FollowIssue::OutsideLan) => {
                    live.follow.insert(f.id, NetIssue::AddressOutsideLan { forward: f.id });
                }
                Decision::Warn(FollowIssue::AddressTaken { vmid }) => {
                    live.follow.insert(f.id, NetIssue::AddressTaken { forward: f.id, vmid });
                }
            }
        }
        if moves.is_empty() {
            return;
        }
        let mut next = forwards.clone();
        for (id, ip) in &moves {
            if let Some(f) = next.iter_mut().find(|f| f.id == *id) {
                f.config.address = *ip;
            }
        }
        let applied = match self.machine(host).await {
            Ok(machine) => Self::push_host(&machine, &all_vps, &next).await,
            Err(refusal) => Err(refusal),
        };
        if let Err(refusal) = applied {
            tracing::warn!(?refusal, "não foi possível seguir o novo endereço");
            return;
        }
        let Ok(revision) = self.store.revision() else { return };
        let saved = self.store.change(revision, |tx| {
            for (id, _) in &moves {
                if let Some(f) = next.iter().find(|f| f.id == *id) {
                    tx.update(*id, &f.config)?;
                }
            }
            Ok(())
        });
        let mut live = self.live();
        for (id, ip) in &moves {
            live.pending.remove(id);
            live.follow.remove(id);
            tracing::info!(forward = id, %ip, "porta seguiu o novo endereço da máquina");
        }
        if let Err(error) = saved {
            tracing::error!(%error, "endereço novo aplicado mas não gravado");
        }
    }

    /// Trabalho periódico: prazos da troca, leitura das máquinas e endereços que mudaram.
    pub async fn tick(&self) {
        let _ = self.expire();
        self.refresh_now().await;
        self.follow().await;
    }
}
