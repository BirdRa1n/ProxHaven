mod common;

use std::sync::Arc;
use std::time::Duration;

use common::machine::{EMPTY_RULES, Fake, FakeMachine, FakeMachines};
use helper::net::{Net, Refusal};
use network::PortNumber;
use protocol::network::{NetErrorCode, NetOp, NetReply, NetworkRequest, NetworkView, PeerRole, SecretText, VpsState};
use tempfile::TempDir;

const IDENTITY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFICTICIAAAA";
const KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nficticia\n-----END OPENSSH PRIVATE KEY-----\n";

struct Lab {
    _dir: TempDir,
    net: Arc<Net>,
    host: FakeMachine,
    vps: FakeMachine,
}

fn lab() -> Lab {
    let dir = tempfile::tempdir().unwrap();
    let machines = FakeMachines::default();
    machines.host.with(|f| {
        f.rules = EMPTY_RULES.into();
        f.addresses = "5: vmbr0    inet 192.168.1.10/24 scope global vmbr0\n".into();
        f.route = "default via 192.168.1.1 dev vmbr0\n".into();
        f.live_wireguard = true;
    });
    let vps = FakeMachine::new(Fake {
        rules: EMPTY_RULES.into(),
        addresses: "2: ens3    inet 203.0.113.7/24 scope global ens3\n".into(),
        route: "default via 203.0.113.1 dev ens3\n".into(),
        identity: Some(IDENTITY.into()),
        live_wireguard: true,
        ..Fake::default()
    });
    machines.add_vps("vps.example.com", vps.clone());
    let net = Net::open(dir.path(), dir.path().join("absent.db"), Arc::new(machines.clone()))
        .unwrap()
        .with_handshake_wait(Duration::from_millis(10));
    Lab { _dir: dir, net, host: machines.host.clone(), vps }
}

impl Lab {
    async fn call(&self, op: NetOp) -> Result<NetReply, Refusal> {
        let revision = Some(self.net.store().revision().unwrap());
        self.net.handle("root@pam", NetworkRequest { revision, op }).await
    }

    async fn run(&self, op: NetOp) -> Result<NetworkView, Refusal> {
        match self.call(op).await? {
            NetReply::View { view } => Ok(*view),
            other => panic!("{other:?}"),
        }
    }

    fn conf(&self, machine: &FakeMachine, name: &str) -> String {
        machine.with(|f| f.confs.get(name).cloned().unwrap_or_default())
    }

    async fn ready(&self) -> NetworkView {
        self.run(add()).await.unwrap();
        self.run(NetOp::TrustHostKey { id: 1, key: shown(IDENTITY) }).await.unwrap();
        self.run(NetOp::InstallWireguard { id: 1 }).await.unwrap();
        self.run(NetOp::ConnectHost { id: 1 }).await.unwrap()
    }
}

/// Como o `ssh-keygen -lf` mostra, para comparar com o que aparece no console do provedor.
fn shown(key: &str) -> String {
    helper::run::fingerprint(key).unwrap()
}

fn add() -> NetOp {
    NetOp::AddVps {
        name: "Nuvem".to_owned().try_into().unwrap(),
        host: "vps.example.com".to_owned().try_into().unwrap(),
        port: PortNumber::new(22).unwrap(),
        user: "ubuntu".to_owned().try_into().unwrap(),
        key: SecretText(KEY.into()),
    }
}

#[tokio::test]
async fn nothing_runs_on_a_new_vps_before_its_identity_is_confirmed() {
    let lab = lab();
    let view = lab.run(add()).await.unwrap();
    let vps = &view.vps[0];
    assert_eq!((vps.state, vps.seen_host_key.as_deref()), (VpsState::Untrusted, Some(shown(IDENTITY).as_str())));
    assert_eq!(lab.vps.with(|f| f.calls.len()), 0);
    let wrong = lab.run(NetOp::TrustHostKey { id: 1, key: "ssh-ed25519 OUTRA".into() }).await;
    assert_eq!(wrong.unwrap_err().code, NetErrorCode::ConfirmationMismatch);
    assert_eq!(lab.run(NetOp::DetectVps { id: 1 }).await.unwrap_err().code, NetErrorCode::HostKeyUnknown);

    let view = lab.run(NetOp::TrustHostKey { id: 1, key: shown(IDENTITY) }).await.unwrap();
    let vps = &view.vps[0];
    assert_eq!((vps.state, vps.public.as_ref().map(|i| i.as_str())), (VpsState::NoWireguard, Some("ens3")));

    let NetOp::AddVps { name, host, port, user, .. } = add() else { unreachable!() };
    let bad = NetOp::AddVps { name, host, port, user, key: SecretText("senha".into()) };
    assert_eq!(lab.run(bad).await.unwrap_err().code, NetErrorCode::Denied, "só aceita chave privada");
    let audit = lab.net.store().audit_since(0).unwrap();
    assert!(audit.iter().all(|a| !a.target.contains("ficticia")));
}

#[tokio::test]
async fn installing_and_connecting_builds_the_tunnel_on_both_sides() {
    let lab = lab();
    lab.run(add()).await.unwrap();
    lab.run(NetOp::TrustHostKey { id: 1, key: shown(IDENTITY) }).await.unwrap();
    let view = lab.run(NetOp::InstallWireguard { id: 1 }).await.unwrap();
    assert_eq!((view.vps[0].state, view.vps[0].address.as_deref()), (VpsState::NotConnected, Some("10.10.0.1/24")));
    let vps_conf = lab.conf(&lab.vps, "wg0");
    assert!(vps_conf.contains("ListenPort = 51820") && vps_conf.contains("Address = 10.10.0.1/24"), "{vps_conf}");

    let view = lab.run(NetOp::ConnectHost { id: 1 }).await.unwrap();
    let vps = &view.vps[0];
    assert_eq!((vps.state, vps.gateway), (VpsState::Ready, Some("10.10.0.2".parse().unwrap())));
    let host_conf = lab.conf(&lab.host, "wg0");
    assert!(
        host_conf.contains("Endpoint = vps.example.com:51820") && host_conf.contains("Address = 10.10.0.2/24"),
        "{host_conf}"
    );
    assert!(host_conf.contains("AllowedIPs = 10.10.0.0/24") && host_conf.contains("PersistentKeepalive = 25"));
    assert!(lab.conf(&lab.vps, "wg0").contains("AllowedIPs = 10.10.0.2/32"));
    assert_eq!(vps.peers.iter().filter(|p| p.role == PeerRole::Host).count(), 1);

    let view = lab.run(NetOp::DetectVps { id: 1 }).await.unwrap();
    assert_eq!(view.vps[0].state, VpsState::Ready, "o túnel é reconhecido");
    assert_eq!(view.vps[0].peers.iter().filter(|p| p.role == PeerRole::Host).count(), 1, "sem repetir");
    assert_eq!(lab.run(NetOp::ConnectHost { id: 1 }).await.unwrap_err().code, NetErrorCode::Failed);
}

#[tokio::test]
async fn devices_get_their_configuration_once() {
    let lab = lab();
    lab.ready().await;
    let reply = lab.call(NetOp::AddDevice { vps: 1, name: "Celular".to_owned().try_into().unwrap() }).await.unwrap();
    let NetReply::Device { text, view } = reply else { panic!() };
    assert!(text.0.contains("PrivateKey = ") && text.0.contains("Address = 10.10.0.3/24"), "{:?}", text.0);
    assert!(text.0.contains("Endpoint = vps.example.com:51820") && text.0.contains("AllowedIPs = 10.10.0.0/24"));
    let device = view.vps[0].peers.iter().find(|p| p.role == PeerRole::Device).unwrap().clone();
    assert_eq!(device.address, "10.10.0.3/32");
    let conf = lab.conf(&lab.vps, "wg0");
    assert!(conf.contains("# Celular") && conf.contains(device.key.as_str()));
    let private = text.0.lines().find(|l| l.starts_with("PrivateKey")).unwrap().to_owned();
    assert!(!format!("{:?}", lab.net.view().unwrap()).contains(&private[13..]), "a chave não fica guardada");

    let view = lab.run(NetOp::RemovePeer { vps: 1, key: device.key.clone() }).await.unwrap();
    assert!(!view.vps[0].peers.iter().any(|p| p.key == device.key));
    assert!(!lab.conf(&lab.vps, "wg0").contains(device.key.as_str()));
    let host = view.vps[0].peers.iter().find(|p| p.role == PeerRole::Host).unwrap().key.clone();
    assert_eq!(lab.run(NetOp::RemovePeer { vps: 1, key: host }).await.unwrap_err().code, NetErrorCode::InvalidTarget);
}

#[tokio::test]
async fn rotating_keeps_the_old_key_when_the_new_one_does_not_connect() {
    let lab = lab();
    let view = lab.ready().await;
    let old = view.vps[0].peers.iter().find(|p| p.role == PeerRole::Host).unwrap().key.clone();
    let (host_before, vps_before) = (lab.conf(&lab.host, "wg0"), lab.conf(&lab.vps, "wg0"));
    lab.vps.with(|f| f.no_handshake = true);
    let refused = lab.run(NetOp::RotateKeys { id: 1 }).await.unwrap_err();
    assert_eq!(refused, Refusal::with(NetErrorCode::Failed, "no_handshake"));
    assert_eq!((lab.conf(&lab.host, "wg0"), lab.conf(&lab.vps, "wg0")), (host_before.clone(), vps_before));

    lab.vps.with(|f| f.no_handshake = false);
    let view = lab.run(NetOp::RotateKeys { id: 1 }).await.unwrap();
    let new = view.vps[0].peers.iter().find(|p| p.role == PeerRole::Host).unwrap().key.clone();
    assert_ne!(new, old);
    assert_ne!(lab.conf(&lab.host, "wg0"), host_before);
    let vps_conf = lab.conf(&lab.vps, "wg0");
    assert!(vps_conf.contains(new.as_str()) && !vps_conf.contains(old.as_str()));
}

#[tokio::test]
async fn removing_a_vps_needs_the_list_of_its_ports() {
    let lab = lab();
    lab.ready().await;
    let forward = protocol::network::ForwardInput {
        id: None,
        vps: 1,
        port: PortNumber::new(7777).unwrap(),
        protocol: network::Protocol::Tcp,
        target: protocol::network::Target::Address { ip: "192.168.1.141".parse().unwrap() },
        target_port: PortNumber::new(7777).unwrap(),
        path: None,
        description: None,
        enabled: true,
    };
    lab.run(NetOp::SaveForward { forward }).await.unwrap();
    let wrong = lab.run(NetOp::RemoveVps { id: 1, forwards: vec![] }).await;
    assert_eq!(wrong.unwrap_err().code, NetErrorCode::ConfirmationMismatch);
    let view = lab.run(NetOp::RemoveVps { id: 1, forwards: vec![1] }).await.unwrap();
    assert!(view.vps.is_empty() && view.forwards.is_empty());
    assert!(lab.conf(&lab.host, "wg0").is_empty(), "o túnel do servidor sai");
    assert!(!lab.host.rules().contains("pxh:1") && !lab.vps.rules().contains("pxh:1"));
}

#[tokio::test]
async fn a_changed_identity_stops_all_access() {
    let lab = lab();
    lab.ready().await;
    lab.vps.with(|f| f.identity = Some("ssh-ed25519 OUTRA".into()));
    lab.net.refresh_now().await;
    assert_eq!(lab.net.view().unwrap().vps[0].state, VpsState::HostKeyChanged);
    assert_eq!(lab.run(NetOp::DetectVps { id: 1 }).await.unwrap_err().code, NetErrorCode::HostKeyChanged);
}

const NEW_IDENTITY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINOVANOVAAAA";

#[tokio::test]
async fn a_changed_identity_can_be_accepted_on_purpose() {
    let lab = lab();
    lab.ready().await;
    lab.vps.with(|f| f.identity = Some(NEW_IDENTITY.into()));
    let calls = lab.vps.with(|f| f.calls.len());
    lab.net.refresh_now().await;
    let vps = lab.net.view().unwrap().vps.remove(0);
    assert_eq!((vps.state, vps.seen_host_key), (VpsState::HostKeyChanged, Some(shown(NEW_IDENTITY))));
    assert_eq!(lab.vps.with(|f| f.calls.len()), calls, "nada roda na máquina de identidade nova");

    let old = lab.run(NetOp::TrustHostKey { id: 1, key: shown(IDENTITY) }).await;
    assert_eq!(old.unwrap_err().code, NetErrorCode::ConfirmationMismatch);
    let view = lab.run(NetOp::TrustHostKey { id: 1, key: shown(NEW_IDENTITY) }).await.unwrap();
    assert_eq!((view.vps[0].state, view.vps[0].seen_host_key.as_deref()), (VpsState::Ready, None));
    lab.net.refresh_now().await;
    assert_eq!(lab.net.view().unwrap().vps[0].state, VpsState::Ready);
}

#[tokio::test]
async fn a_reinstalled_vps_is_not_accepted_as_the_same_one() {
    let lab = lab();
    let before = lab.ready().await;
    lab.vps.with(|f| {
        f.identity = Some(NEW_IDENTITY.into());
        f.confs.clear();
    });
    lab.net.refresh_now().await;
    let refused = lab.run(NetOp::TrustHostKey { id: 1, key: shown(NEW_IDENTITY) }).await.unwrap_err();
    assert_eq!(refused, Refusal::with(NetErrorCode::Failed, "vps_reinstalled"));
    let after = lab.net.view().unwrap();
    assert_eq!((after.vps[0].state, after.revision), (VpsState::HostKeyChanged, before.revision));
    assert_eq!(after.vps[0].address, before.vps[0].address, "o cadastro continua igual");
}
