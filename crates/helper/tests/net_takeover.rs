mod common;

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;

use common::machine::{EMPTY_RULES, Fake, FakeMachine, FakeMachines, restore};
use helper::net::{Net, Refusal};
use network::{HostNet, Owner, Path, PortNumber, Protocol, Snapshot, VpsNet, apply_input, host_chains, vps_chains};
use protocol::network::{
    Choice, FindingKind, NetErrorCode, NetOp, NetReply, NetworkRequest, NetworkView, Place, PlaceState, Reach,
    RollbackReason, Stage, Target,
};
use tempfile::TempDir;

const IDENTITY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFICTICIA";
const SCHEMA: &str = include_str!("../../legacy/tests/fixtures/schema_v2.sql");

fn wg_key(n: u8) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode([n; 32])
}

fn rule(id: i64, port: u16, protocol: Protocol, path: Path, target: &str) -> network::Forward {
    network::Forward {
        id,
        port: PortNumber::new(port).unwrap(),
        protocol,
        path,
        target: target.parse().unwrap(),
        target_port: PortNumber::new(port).unwrap(),
        enabled: true,
    }
}

/// Máquina com as cadeias do WG Manager ligadas, como ele deixa.
fn legacy_rules(chains: &network::Chains, extra: &str) -> String {
    let ours = restore(EMPTY_RULES, &apply_input(chains, &Snapshot::parse(EMPTY_RULES), Some(Owner::Legacy))).unwrap();
    let legacy = ours.replace("PXH-", "WGM-").replace("pxh:", "wgm:");
    legacy.replace("COMMIT\n*filter", &format!("{extra}COMMIT\n*filter"))
}

struct Lab {
    _dir: TempDir,
    state: std::path::PathBuf,
    net: Arc<Net>,
    machines: FakeMachines,
    host: FakeMachine,
    vps: FakeMachine,
}

const VPS1: Place = Place::Vps { id: 1 };

fn lab() -> Lab {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("wg-manager");
    std::fs::create_dir_all(base.join("keys")).unwrap();
    std::fs::write(base.join("keys/vps_1.key"), "-----BEGIN OPENSSH PRIVATE KEY-----\nficticia\n").unwrap();
    let data = format!(
        "INSERT INTO vps (id, name, host, ssh_port, ssh_user, ssh_key_path, ssh_host_key, wg_public_key, wg_private_key, wg_address, wg_listen_port, wg_interface, pub_interface, gw_ip, gw_iface, lan_iface) VALUES
           (1, 'Nuvem', 'vps.example.com', 22, 'ubuntu', 'keys/vps_1.key', '{IDENTITY}', '{}', 'privada', '10.10.0.1/24', 51820, 'wg0', 'ens3', '10.10.0.2', 'wg0', 'vmbr0');
         INSERT INTO lxc (id, vmid, name, wg_public_key, wg_private_key, wg_address, wg_vps_id) VALUES (1, 107, 'mqtt', '{}', 'privada', '10.10.0.3', 1);
         INSERT INTO port_rules (id, vps_id, lxc_id, vmid, port, protocol, mode, target_ip, target_port, enabled, source) VALUES
           (15, 1, 1, 107, 1883, 'tcp', 'direct', '10.10.0.3', 1883, 1, 'panel'),
           (16, 1, NULL, 109, 7777, 'tcp,udp', 'host', '192.168.1.141', 7777, 1, 'panel'),
           (17, 1, NULL, NULL, 1080, 'tcp', 'host', '192.168.1.141', 1080, 0, 'panel');",
        wg_key(1),
        wg_key(3)
    );
    let legacy_db = base.join("data.db");
    rusqlite::Connection::open(&legacy_db).unwrap().execute_batch(&format!("{SCHEMA}{data}")).unwrap();

    // Nas máquinas, a 1080 continua ativa mesmo desligada no WG Manager.
    let all = [
        rule(15, 1883, Protocol::Tcp, Path::Direct, "10.10.0.3"),
        rule(16, 7777, Protocol::Both, Path::Host, "192.168.1.141"),
        rule(17, 1080, Protocol::Tcp, Path::Host, "192.168.1.141"),
    ];
    let net = VpsNet {
        public: "ens3".to_owned().try_into().unwrap(),
        wg: "wg0".to_owned().try_into().unwrap(),
        gateway: Some("10.10.0.2".parse().unwrap()),
    };
    let stray = "-A PREROUTING -i ens3 -p tcp -m tcp --dport 9999 -j DNAT --to-destination 10.10.0.9:9999\n";
    let vps = FakeMachine::new(Fake {
        rules: legacy_rules(&vps_chains(&all, &net), stray),
        wireguard: format!(
            "wg0\t(none)\t{}\t51820\toff\nwg0\t{}\t(none)\t(none)\t10.10.0.2/32\t1700000000\t1\t2\t25\n",
            wg_key(1),
            wg_key(2)
        ),
        addresses: "2: ens3    inet 203.0.113.7/24 scope global ens3\n".into(),
        route: "default via 203.0.113.1 dev ens3\n".into(),
        identity: Some(IDENTITY.into()),
        ..Fake::default()
    });
    let machines = FakeMachines::default();
    let host_net = HostNet { wg: "wg0".to_owned().try_into().unwrap(), lan: "vmbr0".to_owned().try_into().unwrap() };
    let host_list: Vec<_> = all[1..].iter().map(|r| (r.clone(), host_net.clone())).collect();
    machines.host.with(|f| {
        f.rules = legacy_rules(&host_chains(&host_list), "");
        f.addresses =
            "5: vmbr0    inet 192.168.1.10/24 scope global vmbr0\n7: wg0    inet 10.10.0.2/24 scope global wg0\n"
                .into();
        f.route = "default via 192.168.1.1 dev vmbr0\n".into();
        f.wireguard = format!(
            "wg0\t(none)\t{}\t0\toff\nwg0\t{}\t(none)\t(none)\t10.10.0.0/24\t1700000000\t1\t2\t25\n",
            wg_key(2),
            wg_key(1)
        );
        f.legacy_active = true;
    });
    machines.add_vps("vps.example.com", vps.clone());
    let state = dir.path().join("state");
    let net = Net::open(&state, legacy_db, Arc::new(machines.clone())).unwrap();
    Lab { _dir: dir, state, net, host: machines.host.clone(), vps, machines }
}

impl Lab {
    async fn run(&self, op: NetOp) -> Result<NetworkView, Refusal> {
        let revision = Some(self.net.store().revision().unwrap());
        match self.net.handle("root@pam", NetworkRequest { revision, op }).await? {
            NetReply::View { view } => Ok(*view),
            other => panic!("{other:?}"),
        }
    }

    fn owner(&self, machine: &FakeMachine) -> Option<Owner> {
        Snapshot::parse(&machine.rules()).owner()
    }

    async fn until_stopped(&self) -> NetworkView {
        self.run(NetOp::Inspect).await.unwrap();
        self.run(NetOp::BackUp).await.unwrap();
        self.run(NetOp::StopLegacy).await.unwrap()
    }

    async fn taken(&self) -> NetworkView {
        self.until_stopped().await;
        for place in [VPS1, Place::Host] {
            self.run(NetOp::Take { place }).await.unwrap();
            self.run(NetOp::Keep { place }).await.unwrap();
        }
        self.net.view().unwrap()
    }
}

#[tokio::test]
async fn inspecting_copies_the_old_panel_and_lists_what_does_not_match() {
    let lab = lab();
    let view = lab.net.view().unwrap();
    assert_eq!((view.takeover.stage, view.editable), (Stage::Idle, false));
    let view = lab.run(NetOp::Inspect).await.unwrap();
    assert_eq!(view.takeover.stage, Stage::Inspected);
    let ids: Vec<_> = view.forwards.iter().map(|f| (f.id, f.port.get(), f.path, f.enabled)).collect();
    assert_eq!(ids, [(15, 1883, Path::Direct, true), (16, 7777, Path::Host, true), (17, 1080, Path::Host, false)]);
    assert_eq!(view.forwards[0].target, Target::Guest { vmid: 107 });
    assert_eq!(view.vps[0].name, "Nuvem");
    let places: Vec<_> = view.takeover.places.iter().map(|p| (p.place, p.state.clone())).collect();
    assert_eq!(places, [(VPS1, PlaceState::Legacy), (Place::Host, PlaceState::Legacy)]);
    let kinds: Vec<_> = view.takeover.findings.iter().map(|f| (f.place, f.what.clone())).collect();
    assert!(
        kinds.contains(&(Some(VPS1), FindingKind::DisabledButActive { port: 1080, protocol: Protocol::Tcp })),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(Some(Place::Host), FindingKind::DisabledButActive { port: 1080, protocol: Protocol::Tcp }))
    );
    let stray = view
        .takeover
        .findings
        .iter()
        .find(|f| matches!(f.what, FindingKind::NotRegistered { port: 9999, .. }))
        .unwrap();
    assert_eq!((stray.choice, stray.choices.contains(&Choice::Import)), (Some(Choice::Leave), true));
    assert_eq!(view.vps[0].peers.iter().filter(|p| p.role == protocol::network::PeerRole::Host).count(), 1);
    assert_eq!(lab.owner(&lab.vps), Some(Owner::Legacy), "ler não muda nada");
    assert_eq!(lab.vps.with(|f| f.persisted), 0);

    // Repetir mantém as decisões.
    lab.run(NetOp::Decide { finding: stray.id.clone(), choice: Choice::Import }).await.unwrap();
    let view = lab.run(NetOp::Inspect).await.unwrap();
    assert_eq!(view.takeover.findings.iter().find(|f| f.id == stray.id).unwrap().choice, Some(Choice::Import));
    assert_eq!(view.forwards.len(), 3, "sem duplicar");
}

#[tokio::test]
async fn the_backup_comes_before_anything_changes() {
    let lab = lab();
    assert_eq!(lab.run(NetOp::BackUp).await.unwrap_err().code, NetErrorCode::TakeoverOrder);
    let view = lab.run(NetOp::Inspect).await.unwrap();
    let stray = view
        .takeover
        .findings
        .iter()
        .find(|f| matches!(f.what, FindingKind::NotRegistered { port: 9999, .. }))
        .unwrap();
    lab.run(NetOp::Decide { finding: stray.id.clone(), choice: Choice::Import }).await.unwrap();
    assert_eq!(lab.run(NetOp::StopLegacy).await.unwrap_err().code, NetErrorCode::TakeoverOrder);
    let view = lab.run(NetOp::BackUp).await.unwrap();
    assert_eq!(view.takeover.stage, Stage::BackedUp);
    let folder = std::fs::read_dir(lab.state.join("backups")).unwrap().next().unwrap().unwrap().path();
    assert!(std::fs::read_to_string(folder.join("vps-1/rules")).unwrap().contains("WGM-PRE"));
    assert!(std::fs::read_to_string(folder.join("host/rules")).unwrap().contains("wgm:16"));
    assert!(folder.join("wg-manager.db").exists());
    assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
    let imported = view.forwards.iter().find(|f| f.port.get() == 9999).expect("trazida para o painel");
    assert_eq!((imported.path, imported.address), (Path::Direct, "10.10.0.9".parse().unwrap()));
    assert!(lab.machines.host.with(|f| f.legacy_active), "o WG Manager só para no passo seguinte");
}

#[tokio::test]
async fn each_machine_is_taken_in_order_and_kept_on_request() {
    let lab = lab();
    assert_eq!(lab.run(NetOp::Take { place: VPS1 }).await.unwrap_err().code, NetErrorCode::TakeoverOrder);
    let view = lab.until_stopped().await;
    assert_eq!(view.takeover.stage, Stage::Stopped);
    assert!(!lab.host.with(|f| f.legacy_active));
    assert_eq!(lab.run(NetOp::Take { place: Place::Host }).await.unwrap_err().code, NetErrorCode::TakeoverOrder);

    let view = lab.run(NetOp::Take { place: VPS1 }).await.unwrap();
    assert!(matches!(view.takeover.places[0].state, PlaceState::Trying { .. }));
    assert_eq!(lab.owner(&lab.vps), Some(Owner::ProxHaven));
    assert!(lab.vps.with(|f| f.armed), "a volta fica agendada");
    let checks: Vec<_> = view.takeover.places[0].checks.iter().map(|c| (c.forward, c.before, c.after)).collect();
    assert_eq!(checks, [(15, Reach::Open, Reach::Open), (16, Reach::Open, Reach::Open)]);
    let rules = lab.vps.rules();
    assert!(rules.contains("pxh:15") && !rules.contains("pxh:17"), "a desligada não volta: {rules}");
    assert!(rules.contains("wgm:17"), "as do WG Manager ficam, só desligadas");

    let view = lab.run(NetOp::Keep { place: VPS1 }).await.unwrap();
    assert_eq!(view.takeover.places[0].state, PlaceState::Taken);
    assert!(!lab.vps.with(|f| f.armed) && lab.vps.with(|f| f.persisted) == 1);
    assert!(!view.editable, "ainda falta o servidor");

    lab.run(NetOp::Take { place: Place::Host }).await.unwrap();
    let view = lab.run(NetOp::Keep { place: Place::Host }).await.unwrap();
    assert!(matches!(view.takeover.stage, Stage::Done { .. }) && view.editable);
    assert_eq!(lab.owner(&lab.host), Some(Owner::ProxHaven));
}

#[tokio::test]
async fn a_port_that_stops_answering_hands_the_machine_back() {
    let lab = lab();
    lab.until_stopped().await;
    *lab.machines.break_on_swap.lock().unwrap() = true;
    let view = lab.run(NetOp::Take { place: VPS1 }).await.unwrap();
    assert_eq!(view.takeover.places[0].state, PlaceState::RolledBack { reason: RollbackReason::CheckFailed });
    assert_eq!(view.takeover.places[0].checks[0].after, Reach::Closed);
    assert_eq!(lab.owner(&lab.vps), Some(Owner::Legacy));

    *lab.machines.break_on_swap.lock().unwrap() = false;
    lab.run(NetOp::Take { place: VPS1 }).await.unwrap();
    let view = lab.run(NetOp::GiveBack { place: VPS1 }).await.unwrap();
    assert_eq!(view.takeover.places[0].state, PlaceState::RolledBack { reason: RollbackReason::Asked });
    assert_eq!(lab.owner(&lab.vps), Some(Owner::Legacy));
}

#[tokio::test]
async fn keeping_too_late_finds_the_machine_already_back() {
    let lab = lab();
    lab.until_stopped().await;
    lab.run(NetOp::Take { place: VPS1 }).await.unwrap();
    lab.vps.with(|f| f.fired = true);
    assert_eq!(lab.run(NetOp::Keep { place: VPS1 }).await.unwrap_err().code, NetErrorCode::Expired);
    let state = lab.net.view().unwrap().takeover.places[0].state.clone();
    assert_eq!(state, PlaceState::RolledBack { reason: RollbackReason::Expired });
}

#[tokio::test]
async fn undoing_gives_everything_back_and_lists_what_changed() {
    let lab = lab();
    lab.taken().await;
    let forward = protocol::network::ForwardInput {
        id: None,
        vps: 1,
        port: PortNumber::new(8084).unwrap(),
        protocol: Protocol::Tcp,
        target: Target::Guest { vmid: 107 },
        target_port: PortNumber::new(8084).unwrap(),
        path: None,
        description: None,
        enabled: true,
    };
    lab.run(NetOp::SaveForward { forward }).await.unwrap();
    let view = lab.run(NetOp::UndoTakeover).await.unwrap();
    assert_eq!(view.takeover.stage, Stage::Undone);
    assert!(!view.editable);
    assert_eq!((lab.owner(&lab.vps), lab.owner(&lab.host)), (Some(Owner::Legacy), Some(Owner::Legacy)));
    assert!(lab.host.with(|f| f.legacy_active), "o WG Manager volta a rodar");
    assert_eq!(view.takeover.changes_since.len(), 1, "{:?}", view.takeover.changes_since);
    assert!(view.takeover.changes_since[0].contains("8084"));
}

#[tokio::test]
async fn cleaning_up_removes_the_old_chains_for_good() {
    let lab = lab();
    let view = lab.taken().await;
    let stray = view
        .takeover
        .findings
        .iter()
        .find(|f| matches!(f.what, FindingKind::NotRegistered { port: 9999, .. }))
        .unwrap()
        .clone();
    assert_eq!(
        lab.run(NetOp::RemoveLeftovers { findings: vec![stray.id.clone()] }).await.unwrap_err().code,
        NetErrorCode::ConfirmationMismatch
    );
    lab.run(NetOp::Decide { finding: stray.id.clone(), choice: Choice::RemoveLater }).await.unwrap();
    lab.run(NetOp::RemoveLeftovers { findings: vec![stray.id.clone()] }).await.unwrap();
    assert!(!lab.vps.rules().contains("--dport 9999"));

    lab.run(NetOp::CleanUp).await.unwrap();
    assert!(!lab.vps.rules().contains("WGM-") && !lab.host.rules().contains("WGM-"));
    assert_eq!(lab.run(NetOp::UndoTakeover).await.unwrap_err().code, NetErrorCode::RollbackUnavailable);
}

#[tokio::test]
async fn reading_the_machines_never_holds_up_keeping_one() {
    let lab = lab();
    lab.until_stopped().await;
    lab.run(NetOp::Take { place: VPS1 }).await.unwrap();
    lab.vps.with(|f| f.slow_read = Some(Duration::from_secs(5)));
    let net = lab.net.clone();
    let reading = tokio::spawn(async move { net.tick().await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    let kept = tokio::time::timeout(Duration::from_secs(1), lab.run(NetOp::Keep { place: VPS1 })).await;
    assert_eq!(kept.expect("a leitura segurou a confirmação").unwrap().takeover.places[0].state, PlaceState::Taken);
    reading.abort();
}

#[tokio::test]
async fn sites_must_be_given_up_on_purpose_before_the_backup() {
    let lab = lab();
    let db = lab._dir.path().join("wg-manager/data.db");
    rusqlite::Connection::open(db)
        .unwrap()
        .execute_batch("INSERT INTO sites (id, hostname, upstream_ip, upstream_port) VALUES (1, 'site.example.com', '192.168.1.50', 80);")
        .unwrap();
    let view = lab.run(NetOp::Inspect).await.unwrap();
    let sites = view.takeover.findings.iter().find(|f| f.id == "sites").unwrap();
    assert_eq!(sites.choice, None, "ninguém decidiu ainda");
    let refused = lab.run(NetOp::BackUp).await.unwrap_err();
    assert_eq!((refused.code, refused.detail.as_deref()), (NetErrorCode::TakeoverOrder, Some("sites")));
    lab.run(NetOp::Decide { finding: "sites".into(), choice: Choice::Accept }).await.unwrap();
    assert_eq!(lab.run(NetOp::BackUp).await.unwrap().takeover.stage, Stage::BackedUp);
}

#[tokio::test]
async fn a_machine_that_cannot_schedule_the_rollback_stops_nothing() {
    let lab = lab();
    lab.vps.with(|f| f.no_timer = true);
    lab.run(NetOp::Inspect).await.unwrap();
    let refused = lab.run(NetOp::BackUp).await.unwrap_err();
    assert_eq!((refused.code, refused.detail.as_deref()), (NetErrorCode::RollbackUnavailable, Some("vps:1")));
    assert_eq!(lab.net.view().unwrap().takeover.stage, Stage::Inspected);
    assert!(lab.host.with(|f| f.legacy_active), "o WG Manager continua ligado");

    lab.vps.with(|f| f.no_timer = false);
    lab.run(NetOp::BackUp).await.unwrap();
    assert!(!lab.vps.with(|f| f.armed) && !lab.host.with(|f| f.armed), "o teste do agendamento não fica armado");
}

#[tokio::test]
async fn a_machine_with_half_the_old_hooks_is_left_alone() {
    let lab = lab();
    lab.until_stopped().await;
    lab.vps.with(|f| f.rules = f.rules.replace("-A FORWARD -j WGM-FWD\n", ""));
    let before = lab.vps.rules();
    assert!(before.contains("-A PREROUTING -j WGM-PRE"), "{before}");
    let refused = lab.run(NetOp::Take { place: VPS1 }).await.unwrap_err();
    assert_eq!((refused.code, refused.detail.as_deref()), (NetErrorCode::Failed, Some("mixed_hooks")));
    assert_eq!(lab.vps.rules(), before, "nenhum gancho mudou");
    assert!(!lab.vps.with(|f| f.armed));
}

#[tokio::test]
async fn keeping_just_after_the_deadline_trusts_the_machine() {
    let lab = lab();
    lab.until_stopped().await;
    lab.run(NetOp::Take { place: VPS1 }).await.unwrap();
    // O prazo daqui passou por pouco, mas a volta ainda não disparou na máquina.
    let mut takeover = lab.net.store().read(|v| v.takeover()).unwrap();
    let late = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 - 2;
    takeover.view.places[0].state = PlaceState::Trying { until: late };
    lab.net.store().save_takeover(&takeover).unwrap();
    assert!(lab.vps.with(|f| f.armed && !f.fired));

    let view = lab.run(NetOp::Keep { place: VPS1 }).await.unwrap();
    assert_eq!(view.takeover.places[0].state, PlaceState::Taken);
    assert_eq!(lab.owner(&lab.vps), Some(Owner::ProxHaven));
    assert_eq!(lab.vps.with(|f| f.persisted), 1, "ficou gravado na máquina");
}

#[tokio::test]
async fn inspecting_again_keeps_what_was_made_in_proxhaven() {
    use helper::store::{Account, Route, SecretOf, Tunnel};
    let lab = lab();
    lab.run(NetOp::Inspect).await.unwrap();
    let store = lab.net.store();
    store
        .change(store.revision().unwrap(), |tx| {
            let account =
                tx.add(None, &Account { name: "Nova".to_owned().try_into().unwrap(), account: "acc-nova".into() })?;
            tx.set_secret(SecretOf::AccountToken(account), &pve_client::Secret::new("token-novo"))?;
            let tunnel = tx.add(
                None,
                &Tunnel {
                    account,
                    tunnel: "33333333-3333-4333-8333-333333333333".into(),
                    name: "novo".into(),
                    place: protocol::network::TunnelPlace::Host,
                },
            )?;
            tx.add(None, &Route { tunnel, host: "novo.example.com".into(), service: "http://192.168.1.60:80".into() })?;
            Ok(())
        })
        .unwrap();
    lab.run(NetOp::Inspect).await.unwrap();
    let (accounts, tunnels, routes) =
        store.read(|v| Ok((v.list::<Account>()?, v.list::<Tunnel>()?, v.list::<Route>()?))).unwrap();
    assert_eq!(accounts.iter().map(|a| a.config.account.as_str()).collect::<Vec<_>>(), ["acc-nova"]);
    let token = store.read(|v| v.secret(SecretOf::AccountToken(accounts[0].id))).unwrap().unwrap();
    assert_eq!(token.expose(), "token-novo");
    assert_eq!((tunnels.len(), routes.len()), (1, 1));
}

#[tokio::test]
async fn ports_are_checked_at_the_same_time() {
    let lab = lab();
    lab.until_stopped().await;
    let view = lab.run(NetOp::Take { place: VPS1 }).await.unwrap();
    let checked: Vec<_> = view.takeover.places[0].checks.iter().map(|c| c.forward).collect();
    assert_eq!(checked, [15, 16], "na ordem do cadastro");
    assert_eq!(lab.machines.reaching.lock().unwrap().1, 2, "uma porta lenta não atrasa as outras");
}
