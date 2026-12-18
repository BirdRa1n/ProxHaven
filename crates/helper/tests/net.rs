mod common;

use std::sync::Arc;

use common::machine::{EMPTY_RULES, Fake, FakeMachine, FakeMachines};
use helper::net::{Net, Refusal};
use helper::store::{Forward, Peer, SecretOf, Vps};
use network::{Path, PortNumber, Protocol};
use protocol::network::{
    ForwardInput, NetErrorCode, NetIssue, NetOp, NetReply, NetworkRequest, NetworkView, PeerRole, Reach, Seen, Target,
};
use pve_client::Secret;
use tempfile::TempDir;

const VPS_HOST: &str = "vps.example.com";

struct Lab {
    _dir: TempDir,
    net: Arc<Net>,
    machines: FakeMachines,
    vps: FakeMachine,
    vps_id: i64,
}

fn wg_key(n: u8) -> network::WgKey {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode([n; 32]).try_into().unwrap()
}

fn lab_with(legacy: bool) -> Lab {
    let dir = tempfile::tempdir().unwrap();
    let legacy_db = dir.path().join("data.db");
    if legacy {
        std::fs::write(&legacy_db, "").unwrap();
    }
    let machines = FakeMachines::default();
    machines.host.with(|f| {
        f.rules = EMPTY_RULES.into();
        f.addresses =
            "5: vmbr0    inet 192.168.1.10/24 scope global vmbr0\n7: wg0    inet 10.10.0.2/24 scope global wg0\n"
                .into();
        f.route = "default via 192.168.1.1 dev vmbr0\n".into();
    });
    let vps = FakeMachine::new(Fake {
        rules: EMPTY_RULES.into(),
        sockets: "tcp LISTEN 0 511 0.0.0.0:80 0.0.0.0:* users:((\"nginx\",pid=1,fd=6))\n".into(),
        wireguard: format!("wg0\t(none)\t{}\t51820\toff\n", wg_key(1)),
        addresses: "2: ens3    inet 203.0.113.7/24 scope global ens3\n4: wg0    inet 10.10.0.1/24 scope global wg0\n"
            .into(),
        route: "default via 203.0.113.1 dev ens3\n".into(),
        ..Fake::default()
    });
    machines.add_vps(VPS_HOST, vps.clone());
    let net = Net::open(dir.path(), legacy_db, Arc::new(machines.clone())).unwrap();
    let store = net.store();
    let vps_id = store
        .change(store.revision().unwrap(), |tx| {
            let id = tx.add(
                None,
                &Vps {
                    name: "VPS 1".to_owned().try_into().unwrap(),
                    host: VPS_HOST.to_owned().try_into().unwrap(),
                    port: PortNumber::new(22).unwrap(),
                    user: "ubuntu".to_owned().try_into().unwrap(),
                    host_key: Some("ssh-ed25519 AAAA".into()),
                    address: Some("10.10.0.1/24".into()),
                    gateway: Some("10.10.0.2".parse().unwrap()),
                    public: Some("ens3".to_owned().try_into().unwrap()),
                    wg: Some("wg0".to_owned().try_into().unwrap()),
                    wg_key: Some(wg_key(1)),
                    wg_port: PortNumber::new(51820),
                    host_wg: Some("wg0".to_owned().try_into().unwrap()),
                    host_lan: Some("vmbr0".to_owned().try_into().unwrap()),
                },
            )?;
            tx.set_secret(SecretOf::SshKey(id), &Secret::new("chave-ficticia"))?;
            tx.add(
                None,
                &Peer {
                    vps: id,
                    key: wg_key(3),
                    name: None,
                    address: "10.10.0.3/32".into(),
                    role: PeerRole::Guest { vmid: 107 },
                },
            )?;
            Ok(id)
        })
        .unwrap();
    Lab { _dir: dir, net, machines, vps, vps_id }
}

fn lab() -> Lab {
    lab_with(false)
}

fn input(lab: &Lab, port: u16, protocol: Protocol, target: Target) -> ForwardInput {
    ForwardInput {
        id: None,
        vps: lab.vps_id,
        port: PortNumber::new(port).unwrap(),
        protocol,
        target,
        target_port: PortNumber::new(port).unwrap(),
        path: None,
        description: None,
        enabled: true,
    }
}

impl Lab {
    fn revision(&self) -> u64 {
        self.net.store().revision().unwrap()
    }

    async fn run(&self, op: NetOp) -> Result<NetworkView, Refusal> {
        let request = NetworkRequest { revision: Some(self.revision()), op };
        match self.net.handle("root@pam", request).await? {
            NetReply::View { view } => Ok(*view),
            other => panic!("resposta inesperada: {other:?}"),
        }
    }

    async fn save(&self, forward: ForwardInput) -> Result<NetworkView, Refusal> {
        self.run(NetOp::SaveForward { forward }).await
    }
}

fn code(result: Result<NetworkView, Refusal>) -> NetErrorCode {
    result.expect_err("deveria recusar").code
}

#[tokio::test]
async fn a_direct_forward_reaches_the_guest_through_the_tunnel() {
    let lab = lab();
    let before = lab.revision();
    let view = lab.save(input(&lab, 1883, Protocol::Tcp, Target::Guest { vmid: 107 })).await.unwrap();
    let rules = lab.vps.rules();
    assert!(rules.contains("-A PXH-PRE -i ens3 -p tcp -m tcp --dport 1883 -m comment --comment \"pxh:1\" -j DNAT --to-destination 10.10.0.3:1883"), "{rules}");
    assert!(rules.contains("-A PREROUTING -j PXH-PRE") && rules.contains("-A FORWARD -j PXH-FWD"));
    assert!(!lab.machines.host.rules().contains("PXH"), "o servidor não participa");
    assert_eq!(lab.vps.with(|f| f.persisted), 1);
    let f = &view.forwards[0];
    assert_eq!(
        (f.path, f.address, f.on_vps, f.on_host, f.reach),
        (Path::Direct, "10.10.0.3".parse().unwrap(), Seen::Active, None, Reach::Open)
    );
    assert_eq!(view.revision, before + 1);
    let audit = lab.net.store().audit_since(0).unwrap();
    assert_eq!((audit[0].action.as_str(), audit[0].result.as_str()), ("network.save_forward", "ok"));
}

#[tokio::test]
async fn a_lan_address_goes_through_the_server() {
    let lab = lab();
    let target = Target::Address { ip: "192.168.1.141".parse().unwrap() };
    let view = lab.save(input(&lab, 7777, Protocol::Both, target)).await.unwrap();
    let vps = lab.vps.rules();
    assert!(
        vps.contains("--dport 7777 -m comment --comment \"pxh:1\" -j DNAT --to-destination 10.10.0.2:7777"),
        "{vps}"
    );
    let host = lab.machines.host.rules();
    assert!(host.contains("-A PXH-PRE -i wg0 -p udp -m udp --dport 7777 -m comment --comment \"pxh:1\" -j DNAT --to-destination 192.168.1.141:7777"), "{host}");
    assert!(host.contains("-A PXH-FWD -d 192.168.1.141/32 -i wg0 -o vmbr0"));
    assert_eq!((view.forwards[0].path, view.forwards[0].on_host), (Path::Host, Some(Seen::Active)));
}

#[tokio::test]
async fn a_guest_without_its_own_tunnel_is_found_on_the_lan() {
    let lab = lab();
    lab.machines.guests.lock().unwrap().insert(101, "name: jogo\nnet0: virtio=BC:24:11:00:00:01,bridge=vmbr0\n".into());
    lab.machines.host.with(|f| f.neighbors = "192.168.1.150 dev vmbr0 lladdr bc:24:11:00:00:01 REACHABLE\n".into());
    let view = lab.save(input(&lab, 27015, Protocol::Udp, Target::Guest { vmid: 101 })).await.unwrap();
    let f = &view.forwards[0];
    assert_eq!((f.path, f.address, f.reach), (Path::Host, "192.168.1.150".parse().unwrap(), Reach::NotTestable));

    lab.machines.host.with(|f| f.neighbors = "192.168.1.151 dev vmbr0 lladdr bc:24:11:00:00:02 STALE\n".into());
    lab.machines.guests.lock().unwrap().insert(102, "net0: virtio=BC:24:11:00:00:02,bridge=vmbr0\n".into());
    assert_eq!(
        code(lab.save(input(&lab, 27016, Protocol::Udp, Target::Guest { vmid: 102 })).await),
        NetErrorCode::AddressUnknown
    );
    assert_eq!(
        code(lab.save(input(&lab, 27017, Protocol::Udp, Target::Guest { vmid: 999 })).await),
        NetErrorCode::InvalidTarget
    );
}

#[tokio::test]
async fn ports_already_taken_are_refused() {
    let lab = lab();
    let guest = Target::Guest { vmid: 107 };
    assert_eq!(code(lab.save(input(&lab, 80, Protocol::Tcp, guest)).await), NetErrorCode::PortInUse, "nginx");
    assert!(lab.save(input(&lab, 80, Protocol::Udp, guest)).await.is_ok(), "outro protocolo");
    lab.save(input(&lab, 8883, Protocol::Both, guest)).await.unwrap();
    assert_eq!(code(lab.save(input(&lab, 8883, Protocol::Tcp, guest)).await), NetErrorCode::PortInUse);
    lab.vps.with(|f| {
        f.rules = f.rules.replace(
            "COMMIT\n*filter",
            "-A PREROUTING -p tcp -m tcp --dport 9000:9100 -j DNAT --to-destination 10.9.9.9\nCOMMIT\n*filter",
        );
    });
    assert_eq!(code(lab.save(input(&lab, 9050, Protocol::Tcp, guest)).await), NetErrorCode::PortInUse);
    let lan = Target::Address { ip: "192.168.1.141".parse().unwrap() };
    lab.machines.host.with(|f| {
        f.rules = f.rules.replace(
            "COMMIT\n*filter",
            "-A PREROUTING -i wg0 -p tcp -m tcp --dport 7000 -j DNAT --to-destination 192.168.1.5\nCOMMIT\n*filter",
        );
    });
    assert_eq!(
        code(lab.save(input(&lab, 7000, Protocol::Tcp, lan)).await),
        NetErrorCode::PortInUse,
        "regra do servidor"
    );
    let mut off = input(&lab, 80, Protocol::Tcp, guest);
    off.enabled = false;
    assert!(lab.save(off).await.is_ok(), "desligada não ocupa a porta");
}

#[tokio::test]
async fn targets_must_match_the_path() {
    let lab = lab();
    let mut wrong = input(&lab, 5000, Protocol::Tcp, Target::Address { ip: "10.10.0.3".parse().unwrap() });
    wrong.path = Some(Path::Host);
    assert_eq!(code(lab.save(wrong).await), NetErrorCode::InvalidTarget);
    let outside = input(&lab, 5000, Protocol::Tcp, Target::Address { ip: "172.16.0.9".parse().unwrap() });
    assert_eq!(code(lab.save(outside).await), NetErrorCode::InvalidTarget, "fora da rede local");
    let mut lost = input(&lab, 5000, Protocol::Tcp, Target::Guest { vmid: 107 });
    lost.vps = 99;
    assert_eq!(code(lab.save(lost).await), NetErrorCode::NotFound);
}

#[tokio::test]
async fn a_failure_on_the_server_undoes_the_vps() {
    let lab = lab();
    let before = lab.vps.rules();
    lab.machines.host.with(|f| f.refuse_apply = true);
    let target = Target::Address { ip: "192.168.1.141".parse().unwrap() };
    let refusal = lab.save(input(&lab, 7777, Protocol::Both, target)).await.unwrap_err();
    assert_eq!(refusal, Refusal::with(NetErrorCode::Failed, "command"), "o texto do comando fica só no registro");
    assert!(!lab.vps.rules().contains("7777"), "{}", lab.vps.rules());
    assert_ne!(lab.vps.rules(), before, "as cadeias ficam ligadas, vazias");
    assert!(lab.net.view().unwrap().forwards.is_empty());
    let audit = lab.net.store().audit_since(0).unwrap();
    assert_eq!(audit[0].result, "network.failed");
}

#[tokio::test]
async fn stale_and_silent_machines_change_nothing() {
    let lab = lab();
    let request = NetworkRequest {
        revision: Some(0),
        op: NetOp::SaveForward { forward: input(&lab, 1883, Protocol::Tcp, Target::Guest { vmid: 107 }) },
    };
    assert_eq!(lab.net.handle("root@pam", request).await.unwrap_err().code, NetErrorCode::Stale);
    lab.vps.with(|f| f.silent = true);
    assert_eq!(
        code(lab.save(input(&lab, 1883, Protocol::Tcp, Target::Guest { vmid: 107 })).await),
        NetErrorCode::Unreachable
    );
    assert!(lab.net.view().unwrap().forwards.is_empty());
}

#[tokio::test]
async fn removing_and_editing_rewrite_the_chains() {
    let lab = lab();
    let target = Target::Address { ip: "192.168.1.141".parse().unwrap() };
    lab.save(input(&lab, 7777, Protocol::Both, target)).await.unwrap();
    let mut moved = input(&lab, 7777, Protocol::Tcp, Target::Guest { vmid: 107 });
    moved.id = Some(1);
    let view = lab.save(moved).await.unwrap();
    assert_eq!(view.forwards[0].path, Path::Direct);
    assert!(!lab.machines.host.rules().contains("pxh:1"), "saiu do servidor");
    assert!(lab.vps.rules().contains("--to-destination 10.10.0.3:7777"));
    let view = lab.run(NetOp::RemoveForward { id: 1 }).await.unwrap();
    assert!(view.forwards.is_empty() && !lab.vps.rules().contains("pxh:1"));
    assert_eq!(code(lab.run(NetOp::RemoveForward { id: 1 }).await), NetErrorCode::NotFound);
}

#[tokio::test]
async fn nothing_changes_while_the_old_panel_is_in_charge() {
    let lab = lab_with(true);
    let view = lab.net.view().unwrap();
    assert!(!view.editable);
    assert_eq!(
        code(lab.save(input(&lab, 1883, Protocol::Tcp, Target::Guest { vmid: 107 })).await),
        NetErrorCode::LegacyActive
    );
    assert_eq!(lab.vps.with(|f| f.calls.len()), 0);
}

#[tokio::test]
async fn reading_the_machines_reports_missing_rules_and_silent_vps() {
    let lab = lab();
    lab.save(input(&lab, 1883, Protocol::Tcp, Target::Guest { vmid: 107 })).await.unwrap();
    lab.vps.with(|f| f.rules = EMPTY_RULES.into());
    lab.net.refresh_now().await;
    let view = lab.net.view().unwrap();
    assert_eq!(view.forwards[0].on_vps, Seen::Missing);
    assert_eq!(view.issues, [NetIssue::RuleMissing { forward: 1 }]);
    assert_eq!(view.vps[0].state, protocol::network::VpsState::Ready);

    lab.run(NetOp::Reapply { vps: None }).await.unwrap();
    assert_eq!(lab.net.view().unwrap().forwards[0].on_vps, Seen::Active);

    lab.vps.with(|f| f.silent = true);
    lab.net.refresh_now().await;
    let view = lab.net.view().unwrap();
    assert!(view.issues.contains(&NetIssue::VpsSilent { vps: lab.vps_id }));
    assert_eq!(view.forwards[0].on_vps, Seen::NoAnswer);
    let _ = lab.net.store().read(|v| v.list::<Forward>()).unwrap();
}

#[tokio::test]
async fn the_socket_answers_for_administrators_only() {
    use protocol::{HelperError, Request, Response};
    let fixture = common::start(|_| {}).await;
    let show = |auth| Request::Network { auth, request: NetworkRequest { revision: None, op: NetOp::Show } };
    let answer = fixture.client.call(show(fixture.auth("admin").await)).await.unwrap();
    let Response::Network(NetReply::View { view }) = answer else { panic!("{answer:?}") };
    assert!(view.editable && view.vps.is_empty(), "sem WG Manager não há troca a fazer");
    let refused = fixture.client.call(show(fixture.auth("viewer").await)).await.unwrap();
    assert_eq!(refused, Response::Error { code: HelperError::Forbidden });
    let stale = Request::Network {
        auth: fixture.auth("admin").await,
        request: NetworkRequest { revision: Some(41), op: NetOp::RemoveForward { id: 1 } },
    };
    let answer = fixture.client.call(stale).await.unwrap();
    assert_eq!(answer, Response::NetworkRefused { code: NetErrorCode::Stale, detail: None });
}

#[tokio::test]
async fn a_port_follows_its_guest_to_a_new_address_after_two_readings() {
    let lab = lab();
    lab.machines
        .guests
        .lock()
        .unwrap()
        .insert(109, "net0: name=eth0,bridge=vmbr0,hwaddr=BC:24:11:00:01:09,ip=dhcp\n".into());
    lab.machines.host.with(|f| f.neighbors = "192.168.1.141 dev vmbr0 lladdr bc:24:11:00:01:09 REACHABLE\n".into());
    let mut forward = input(&lab, 7777, Protocol::Tcp, Target::Guest { vmid: 109 });
    forward.path = Some(Path::Host);
    lab.save(forward).await.unwrap();
    assert!(lab.machines.host.rules().contains("--to-destination 192.168.1.141:7777"));

    lab.machines.host.with(|f| f.neighbors = "192.168.1.145 dev vmbr0 lladdr bc:24:11:00:01:09 REACHABLE\n".into());
    lab.net.tick().await;
    assert_eq!(
        lab.net.view().unwrap().forwards[0].address,
        "192.168.1.141".parse::<std::net::Ipv4Addr>().unwrap(),
        "uma leitura não basta"
    );
    lab.net.tick().await;
    assert_eq!(lab.net.view().unwrap().forwards[0].address, "192.168.1.145".parse::<std::net::Ipv4Addr>().unwrap());
    let host = lab.machines.host.rules();
    assert!(host.contains("--to-destination 192.168.1.145:7777") && !host.contains("192.168.1.141"), "{host}");

    // Outro aparelho no endereço, e a máquina sumida: só avisa.
    lab.machines.host.with(|f| f.neighbors = "192.168.1.145 dev vmbr0 lladdr aa:bb:cc:00:00:01 REACHABLE\n".into());
    lab.net.tick().await;
    assert!(lab.net.view().unwrap().issues.contains(&NetIssue::AddressTaken { forward: 1, vmid: None }));
}

#[test]
fn the_run_folder_is_closed_to_everyone_else() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    std::fs::create_dir(&run).unwrap();
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o750)).unwrap();
    let machines = Arc::new(FakeMachines::default());
    let _net =
        Net::open(&dir.path().join("state"), dir.path().join("absent.db"), machines).unwrap().with_run_dir(run.clone());
    assert_eq!(std::fs::metadata(&run).unwrap().permissions().mode() & 0o777, 0o700);
}
