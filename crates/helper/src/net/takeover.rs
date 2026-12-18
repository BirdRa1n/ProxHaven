//! Troca do WG Manager pelo ProxHaven, uma máquina de cada vez, com volta automática.
//!
//! Etapas: ler (`Inspect`), copiar (`BackUp`), parar o WG Manager (`StopLegacy`), e em cada máquina tomar
//! (`Take`) e manter (`Keep`) ou devolver (`GiveBack`). Até 30 dias depois, `UndoTakeover` volta tudo.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::Arc;

use futures_util::StreamExt;
use network::{Owner, Path, Protocol, Snapshot, VpsNet, hooks_input, host_chains, restore_input, vps_chains};
use protocol::network::{
    Choice, FindingKind, NetErrorCode, Place, PlaceState, PortCheck, Reach, RollbackReason, Stage, Target,
};

use super::ports::{rule, subnet};
use super::refresh::host_rules;
use super::{APPLY_LIMIT, Net, Outcome, READ_LIMIT, Refusal, now};
use crate::run::{LegacyAction, Runner, Script, backup_files, disarmed};
use crate::store::{Forward, Stored, Takeover, Vps};

/// Portas testadas ao mesmo tempo.
const CHECKS_AT_ONCE: usize = 32;
/// Tempo para confirmar uma máquina antes da volta automática.
pub const TRY_SECONDS: u32 = 120;
/// Depois do prazo, quanto esperar antes de dar a máquina como devolvida sem perguntar a ela.
const EXPIRE_GRACE: i64 = 30;
/// Prazo para desfazer a troca.
const UNDO_DAYS: i64 = 30;

/// Onde rodar na máquina e, se for uma VPS, o cadastro dela.
type PlaceAccess = (Arc<dyn Runner>, Option<Stored<Vps>>);

fn order() -> Refusal {
    Refusal::new(NetErrorCode::TakeoverOrder)
}

impl Net {
    fn takeover(&self) -> Outcome<Takeover> {
        Ok(self.store.read(|v| v.takeover())?)
    }

    fn save(&self, expected: u64, takeover: &Takeover) -> Outcome<()> {
        self.store.change(expected, |tx| tx.save_takeover(takeover))?;
        Ok(())
    }

    fn place_runner(&self, place: Place) -> Outcome<PlaceAccess> {
        match place {
            Place::Host => Ok((self.machines.host(), None)),
            Place::Vps { id } => {
                let vps = self.store.read(|v| v.get::<Vps>(id))?.ok_or(Refusal::new(NetErrorCode::NotFound))?;
                Ok((self.vps_runner(&vps)?, Some(vps)))
            }
        }
    }

    /// Cadeias que o ProxHaven quer na máquina.
    fn chains_for(&self, place: Place) -> Outcome<network::Chains> {
        let (all_vps, forwards) = self.store.read(|v| Ok((v.list::<Vps>()?, v.list::<Forward>()?)))?;
        match place {
            Place::Host => Ok(host_chains(&host_rules(&all_vps, &forwards))),
            Place::Vps { id } => {
                let vps = all_vps.iter().find(|v| v.id == id).ok_or(Refusal::new(NetErrorCode::NotFound))?;
                let (Some(public), Some(wg)) = (vps.config.public.clone(), vps.config.wg.clone()) else {
                    return Err(Refusal::with(NetErrorCode::Failed, "vps_not_ready"));
                };
                let list: Vec<_> = forwards.iter().filter(|f| f.config.vps == id).map(rule).collect();
                Ok(vps_chains(&list, &VpsNet { public, wg, gateway: vps.config.gateway }))
            }
        }
    }

    /// Testa pela internet as portas TCP ligadas que passam pela máquina.
    async fn checks(&self, place: Place) -> Outcome<Vec<(i64, Reach)>> {
        let (all_vps, forwards) = self.store.read(|v| Ok((v.list::<Vps>()?, v.list::<Forward>()?)))?;
        let (mut ids, mut probes) = (Vec::new(), Vec::new());
        for f in forwards.iter().filter(|f| f.config.enabled && f.config.protocol != Protocol::Udp) {
            let wanted = match place {
                Place::Vps { id } => f.config.vps == id,
                Place::Host => f.config.path == Path::Host,
            };
            let Some(vps) = all_vps.iter().find(|v| v.id == f.config.vps) else { continue };
            if wanted {
                ids.push(f.id);
                probes.push(self.machines.reach(&vps.config.host, f.config.port));
            }
        }
        // Juntas, para que destinos lentos não gastem o prazo da volta automática.
        let answers: Vec<Reach> = futures_util::stream::iter(probes).buffered(CHECKS_AT_ONCE).collect().await;
        Ok(ids.into_iter().zip(answers).collect())
    }

    pub(super) async fn back_up(&self, expected: u64) -> Outcome<()> {
        let mut takeover = self.takeover()?;
        if takeover.view.stage != Stage::Inspected {
            return Err(order());
        }
        if takeover.view.findings.iter().any(|f| f.choice.is_none()) {
            return Err(Refusal::with(NetErrorCode::TakeoverOrder, "sites"));
        }
        // Cada máquina precisa conseguir agendar a volta antes de o WG Manager parar. Antes da troca,
        // a volta não muda nada se disparar, então o teste é inofensivo.
        for place in &takeover.view.places {
            let (runner, _) = self.place_runner(place.place)?;
            let label = match place.place {
                Place::Host => "host".to_owned(),
                Place::Vps { id } => format!("vps:{id}"),
            };
            if runner.run(&Script::Arm { seconds: 3600 }, READ_LIMIT).await.is_err() {
                return Err(Refusal::with(NetErrorCode::RollbackUnavailable, label));
            }
            runner.run(&Script::Disarm, READ_LIMIT).await?;
        }
        let folder = self.backup_dir().join(now().to_string());
        let private = |path: &PathBuf| DirBuilder::new().recursive(true).mode(0o700).create(path);
        let failed = |e: std::io::Error| {
            tracing::error!(%e, "falha ao gravar a cópia de segurança");
            Refusal::with(NetErrorCode::Failed, "backup")
        };
        private(&folder).map_err(failed)?;
        for place in takeover.view.places.clone() {
            let (runner, _) = self.place_runner(place.place)?;
            let output = runner.run(&Script::Backup, READ_LIMIT).await?;
            let files = backup_files(&output.stdout).ok_or(Refusal::with(NetErrorCode::Failed, "backup_cut"))?;
            let dir = folder.join(match place.place {
                Place::Host => "host".to_owned(),
                Place::Vps { id } => format!("vps-{id}"),
            });
            for (name, text) in files {
                // Nomes vêm do nosso script, mas um `..` nunca sai da pasta.
                if name.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
                    return Err(Refusal::with(NetErrorCode::Failed, "backup_name"));
                }
                let path = dir.join(&name);
                if let Some(parent) = path.parent() {
                    private(&parent.to_path_buf()).map_err(failed)?;
                }
                let mut file =
                    OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).map_err(failed)?;
                file.write_all(text.as_bytes()).and_then(|()| file.sync_all()).map_err(failed)?;
                if fs::read_to_string(&path).map_err(failed)? != text {
                    return Err(Refusal::with(NetErrorCode::Failed, "backup_verify"));
                }
            }
        }
        legacy::snapshot(&self.legacy_db, &folder.join("wg-manager.db")).map_err(|error| {
            tracing::error!(%error, "falha ao copiar o banco do WG Manager");
            Refusal::with(NetErrorCode::Failed, "backup")
        })?;

        // As escolhas de trazer para o painel passam a valer agora, já com a cópia feita.
        let imports: Vec<_> =
            takeover.view.findings.iter().filter(|f| f.choice == Some(Choice::Import)).cloned().collect();
        let forwards = self.store.read(|v| v.list::<Forward>())?;
        let all_vps = self.store.read(|v| v.list::<Vps>())?;
        let audit_from = self.store.audit_since(0)?.last().map_or(0, |a| a.id);
        self.store.change(expected, |tx| {
            for f in &imports {
                match (&f.what, f.place) {
                    (FindingKind::DisabledButActive { port, .. }, Some(place)) => {
                        let found = forwards.iter().find(|x| {
                            x.config.port.get() == *port
                                && match place {
                                    Place::Vps { id } => x.config.vps == id,
                                    Place::Host => x.config.path == Path::Host,
                                }
                        });
                        if let Some(x) = found {
                            tx.update(x.id, &Forward { enabled: true, ..x.config.clone() })?;
                        }
                    }
                    (FindingKind::NotRegistered { port, protocol, target }, Some(Place::Vps { id })) => {
                        let Some(vps) = all_vps.iter().find(|v| v.id == id) else { continue };
                        let Some((address, target_port)) = parse_target(target, *port) else { continue };
                        let Some(port) = network::PortNumber::new(*port) else { continue };
                        let direct = subnet(&vps.config).is_some_and(|n| n.contains(&address));
                        let path = if direct { Path::Direct } else { Path::Host };
                        let forward = Forward {
                            vps: id,
                            port,
                            protocol: *protocol,
                            target: Target::Address { ip: address },
                            target_port,
                            path,
                            path_fixed: true,
                            description: None,
                            enabled: true,
                            address,
                        };
                        tx.add(None, &forward)?;
                    }
                    _ => {}
                }
            }
            takeover.view.stage = Stage::BackedUp;
            takeover.backup = Some(folder.clone());
            takeover.audit_from = audit_from;
            tx.save_takeover(&takeover)
        })?;
        Ok(())
    }

    pub(super) async fn stop_legacy(&self, expected: u64) -> Outcome<()> {
        let mut takeover = self.takeover()?;
        if takeover.view.stage != Stage::BackedUp {
            return Err(order());
        }
        let output = self.machines.host().run(&Script::Legacy(LegacyAction::Stop), APPLY_LIMIT).await?;
        if output.stdout.lines().last().map(str::trim) == Some("active") {
            return Err(Refusal::with(NetErrorCode::Failed, "legacy_still_running"));
        }
        takeover.view.stage = Stage::Stopped;
        self.save(expected, &takeover)
    }

    pub(super) async fn take(&self, expected: u64, place: Place) -> Outcome<()> {
        let mut takeover = self.takeover()?;
        if takeover.view.stage != Stage::Stopped {
            return Err(order());
        }
        let next = takeover.view.places.iter().position(|p| !matches!(p.state, PlaceState::Taken));
        let at =
            takeover.view.places.iter().position(|p| p.place == place).ok_or(Refusal::new(NetErrorCode::NotFound))?;
        if next != Some(at) || matches!(takeover.view.places[at].state, PlaceState::Trying { .. }) {
            return Err(order());
        }
        let (runner, _) = self.place_runner(place)?;
        let chains = self.chains_for(place)?;

        // 1. As nossas cadeias, ainda sem ganchos: nada muda para o tráfego.
        let state = Self::read_state(runner.as_ref()).await?;
        let rules = state.rules.as_deref().ok_or(Refusal::with(NetErrorCode::Failed, "no_iptables"))?;
        let snapshot = Snapshot::parse(rules);
        // Só uma máquina inteira do WG Manager, ou ainda sem ganchos, pode ser trocada com segurança.
        if snapshot.owner() != Some(Owner::Legacy) && snapshot.any_hook() {
            return Err(Refusal::with(NetErrorCode::Failed, "mixed_hooks"));
        }
        runner.run(&Script::ApplyChains(restore_input(&chains)), APPLY_LIMIT).await?;
        let before = self.checks(place).await?;

        // 2. A volta automática fica agendada na própria máquina antes da troca.
        if let Err(error) = runner.run(&Script::Arm { seconds: TRY_SECONDS }, READ_LIMIT).await {
            tracing::error!(%error, "não foi possível agendar a volta automática");
            return Err(Refusal::new(NetErrorCode::RollbackUnavailable));
        }
        takeover.view.places[at].state = PlaceState::Trying { until: now() + i64::from(TRY_SECONDS) };
        self.store.save_takeover(&takeover)?;

        // 3. A troca: liga as nossas e desliga as do WG Manager de uma vez.
        let swapped = match Self::read_state(runner.as_ref()).await {
            Ok(state) => {
                let snapshot = Snapshot::parse(state.rules.as_deref().unwrap_or_default());
                runner.run(&Script::ApplyChains(hooks_input(&snapshot, Some(Owner::ProxHaven))), APPLY_LIMIT).await
            }
            Err(refusal) => {
                return self.roll_back(expected, takeover, at, RollbackReason::CheckFailed, Err(refusal)).await;
            }
        };
        if let Err(error) = swapped {
            return self.roll_back(expected, takeover, at, RollbackReason::CheckFailed, Err(error.into())).await;
        }

        // 4. As portas que respondiam precisam continuar respondendo.
        let after = self.checks(place).await?;
        let checks: Vec<PortCheck> = before
            .iter()
            .map(|(forward, b)| {
                let a = after.iter().find(|(f, _)| f == forward).map_or(Reach::Untested, |(_, r)| *r);
                PortCheck { forward: *forward, before: *b, after: a }
            })
            .collect();
        let broken = checks.iter().any(|c| c.before == Reach::Open && c.after != Reach::Open);
        takeover.view.places[at].checks = checks;
        if broken {
            return self.roll_back(expected, takeover, at, RollbackReason::CheckFailed, Ok(())).await;
        }
        self.save(expected, &takeover)
    }

    /// Volta a máquina ao WG Manager e anota o motivo. `result` é o que a operação devolve.
    async fn roll_back(
        &self,
        expected: u64,
        mut takeover: Takeover,
        at: usize,
        reason: RollbackReason,
        result: Outcome<()>,
    ) -> Outcome<()> {
        let (runner, _) = self.place_runner(takeover.view.places[at].place)?;
        let undone = runner.run(&Script::Rollback, APPLY_LIMIT).await;
        takeover.view.places[at].state = PlaceState::RolledBack { reason };
        self.save(expected, &takeover)?;
        undone?;
        result
    }

    pub(super) async fn keep(&self, expected: u64, place: Place) -> Outcome<()> {
        let mut takeover = self.takeover()?;
        let at =
            takeover.view.places.iter().position(|p| p.place == place).ok_or(Refusal::new(NetErrorCode::NotFound))?;
        let PlaceState::Trying { .. } = takeover.view.places[at].state else { return Err(order()) };
        let (runner, _) = self.place_runner(place)?;
        let output = runner.run(&Script::Disarm, READ_LIMIT).await?;
        // Quem sabe se a volta aconteceu é a máquina, não o relógio daqui.
        if !disarmed(&output) {
            takeover.view.places[at].state = PlaceState::RolledBack { reason: RollbackReason::Expired };
            self.save(expected, &takeover)?;
            return Err(Refusal::new(NetErrorCode::Expired));
        }
        runner.run(&Script::Persist, APPLY_LIMIT).await?;
        takeover.view.places[at].state = PlaceState::Taken;
        if takeover.view.places.iter().all(|p| p.state == PlaceState::Taken) {
            takeover.view.stage = Stage::Done { undo_until: now() + UNDO_DAYS * 86_400 };
        }
        self.save(expected, &takeover)
    }

    pub(super) async fn give_back(&self, expected: u64, place: Place) -> Outcome<()> {
        let takeover = self.takeover()?;
        if takeover.view.stage != Stage::Stopped {
            return Err(order());
        }
        let at =
            takeover.view.places.iter().position(|p| p.place == place).ok_or(Refusal::new(NetErrorCode::NotFound))?;
        if !matches!(takeover.view.places[at].state, PlaceState::Trying { .. } | PlaceState::Taken) {
            return Err(order());
        }
        self.roll_back(expected, takeover, at, RollbackReason::Asked, Ok(())).await?;
        let (runner, _) = self.place_runner(place)?;
        runner.run(&Script::Persist, APPLY_LIMIT).await?;
        Ok(())
    }

    /// Marca como devolvidas as máquinas cujo prazo passou: a volta já aconteceu nelas.
    pub(super) fn expire(&self) -> Outcome<()> {
        // Com uma alteração em andamento, ela decide; a próxima leitura confere de novo.
        let Ok(_turn) = self.queue.try_lock() else { return Ok(()) };
        let mut takeover = self.takeover()?;
        let mut changed = false;
        for p in &mut takeover.view.places {
            // Com folga: o relógio daqui e o da máquina podem diferir um pouco.
            if let PlaceState::Trying { until } = p.state
                && until + EXPIRE_GRACE < now()
            {
                p.state = PlaceState::RolledBack { reason: RollbackReason::Expired };
                changed = true;
            }
        }
        if changed {
            self.store.save_takeover(&takeover)?;
        }
        Ok(())
    }

    pub(super) async fn undo_takeover(&self, expected: u64) -> Outcome<()> {
        let mut takeover = self.takeover()?;
        match takeover.view.stage {
            Stage::Stopped => {}
            Stage::Done { undo_until } if undo_until > now() => {}
            Stage::Done { .. } => return Err(Refusal::new(NetErrorCode::RollbackUnavailable)),
            _ => return Err(order()),
        }
        for at in (0..takeover.view.places.len()).rev() {
            let p = &takeover.view.places[at];
            if matches!(p.state, PlaceState::Taken | PlaceState::Trying { .. }) {
                let (runner, _) = self.place_runner(p.place)?;
                runner.run(&Script::Rollback, APPLY_LIMIT).await?;
                runner.run(&Script::Persist, APPLY_LIMIT).await?;
            }
            takeover.view.places[at].state = PlaceState::Legacy;
        }
        self.machines.host().run(&Script::Legacy(LegacyAction::Start), APPLY_LIMIT).await?;
        let since = self.store.audit_since(takeover.audit_from)?;
        takeover.view.changes_since = since
            .iter()
            .filter(|a| a.result == "ok" && !is_takeover_action(&a.action))
            .map(|a| format!("{} {}", a.action.trim_start_matches("network."), a.target).trim().to_owned())
            .collect();
        takeover.view.stage = Stage::Undone;
        self.save(expected, &takeover)
    }

    /// Apaga das máquinas as regras marcadas para sair.
    pub(super) async fn remove_leftovers(&self, expected: u64, ids: Vec<String>) -> Outcome<()> {
        let mut takeover = self.takeover()?;
        if !matches!(takeover.view.stage, Stage::Done { .. }) {
            return Err(order());
        }
        for id in &ids {
            let f = takeover.view.findings.iter().find(|f| &f.id == id).ok_or(Refusal::new(NetErrorCode::NotFound))?;
            if f.choice != Some(Choice::RemoveLater) {
                return Err(Refusal::new(NetErrorCode::ConfirmationMismatch));
            }
        }
        for id in &ids {
            let Some(f) = takeover.view.findings.iter().find(|f| &f.id == id).cloned() else { continue };
            let (Some(place), Some(line)) = (f.place, f.line.clone()) else { continue };
            let (runner, vps) = self.place_runner(place)?;
            match f.what {
                FindingKind::NeverConnectedPeer { .. } => {
                    let (Some(vps), Ok(key)) = (vps, network::WgKey::try_from(line)) else { continue };
                    let revision = self.store.revision()?;
                    // Sem participante cadastrado, só tira do arquivo.
                    let _ = self.remove_peer(revision, vps.id, key).await;
                }
                _ => {
                    let Some(rule) = line.strip_prefix("-A ") else { continue };
                    let state = Self::read_state(runner.as_ref()).await?;
                    let present = state.rules.as_deref().is_some_and(|r| r.lines().any(|l| l.trim() == line));
                    if present {
                        runner.run(&Script::ApplyChains(format!("*nat\n-D {rule}\nCOMMIT\n")), APPLY_LIMIT).await?;
                        runner.run(&Script::Persist, APPLY_LIMIT).await?;
                    }
                }
            }
        }
        takeover.view.findings.retain(|f| !ids.contains(&f.id));
        let revision = self.store.revision()?;
        self.save(revision.max(expected), &takeover)
    }

    /// Apaga as cadeias do WG Manager. Depois disso não há mais como desfazer.
    pub(super) async fn clean_up(&self, expected: u64) -> Outcome<()> {
        let mut takeover = self.takeover()?;
        if !matches!(takeover.view.stage, Stage::Done { .. }) {
            return Err(order());
        }
        for p in &takeover.view.places {
            let (runner, _) = self.place_runner(p.place)?;
            let state = Self::read_state(runner.as_ref()).await?;
            let rules = state.rules.unwrap_or_default();
            if Snapshot::parse(&rules).owner() != Some(Owner::ProxHaven) {
                return Err(Refusal::with(NetErrorCode::Failed, "not_taken"));
            }
            let mut input = String::new();
            for (table, chains) in [("nat", ["WGM-PRE", "WGM-POST"].as_slice()), ("filter", ["WGM-FWD"].as_slice())] {
                let present: Vec<_> = chains.iter().filter(|c| rules.contains(&format!(":{c} "))).collect();
                if present.is_empty() {
                    continue;
                }
                input += &format!("*{table}\n");
                for c in &present {
                    input += &format!("-F {c}\n");
                }
                for c in &present {
                    input += &format!("-X {c}\n");
                }
                input += "COMMIT\n";
            }
            if !input.is_empty() {
                runner.run(&Script::ApplyChains(input), APPLY_LIMIT).await?;
                runner.run(&Script::Persist, APPLY_LIMIT).await?;
            }
        }
        takeover.view.stage = Stage::Done { undo_until: now() };
        self.save(expected, &takeover)
    }
}

fn is_takeover_action(action: &str) -> bool {
    matches!(
        action.trim_start_matches("network."),
        "inspect" | "decide" | "back_up" | "stop_legacy" | "take" | "keep" | "give_back" | "undo_takeover"
    )
}

/// `192.0.2.5:8080` ou `192.0.2.5`.
fn parse_target(target: &str, port: u16) -> Option<(std::net::Ipv4Addr, network::PortNumber)> {
    let (ip, port) = match target.split_once(':') {
        Some((ip, p)) => (ip, p.split('-').next()?.parse().ok()?),
        None => (target, port),
    };
    Some((ip.parse().ok()?, network::PortNumber::new(port)?))
}
