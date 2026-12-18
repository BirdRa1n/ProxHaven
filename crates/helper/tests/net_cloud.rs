mod common;

use std::sync::Arc;
use std::time::Duration;

use cf_mock::{ACCOUNT, MockCloudflare, TOKEN, TUNNEL};
use common::machine::{EMPTY_RULES, Fake, FakeMachine, FakeMachines};
use helper::net::{Net, Refusal};
use network::PortNumber;
use protocol::network::{
    GuestTask, NetErrorCode, NetOp, NetReply, NetworkRequest, NetworkView, PeerRole, RouteInput, Scheme, SecretText,
    Service, TaskState, TaskView, TunnelPlace, TunnelState,
};
use tempfile::TempDir;

const IDENTITY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFICTICIAAAA";

struct Lab {
    dir: TempDir,
    net: Arc<Net>,
    cf: MockCloudflare,
    host: FakeMachine,
    vps: FakeMachine,
}

async fn lab() -> Lab {
    let dir = tempfile::tempdir().unwrap();
    let cf = MockCloudflare::start().await;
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
    let net = Net::open(&dir.path().join("state"), dir.path().join("absent.db"), Arc::new(machines.clone()))
        .unwrap()
        .with_cloudflare(cf.url())
        .with_run_dir(dir.path().join("run"))
        .with_handshake_wait(Duration::from_millis(10));
    Lab { dir, net, cf, host: machines.host.clone(), vps }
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

    async fn task(&self, vmid: u32, task: GuestTask) -> Result<TaskView, Refusal> {
        match self.call(NetOp::RunGuestTask { vmid, task }).await? {
            NetReply::Task { task } => Ok(task),
            other => panic!("{other:?}"),
        }
    }

    async fn show(&self, id: &str) -> Result<TaskView, Refusal> {
        match self
            .net
            .handle("root@pam", NetworkRequest { revision: None, op: NetOp::ShowTask { id: id.into() } })
            .await?
        {
            NetReply::Task { task } => Ok(task),
            other => panic!("{other:?}"),
        }
    }

    fn task_file(&self, id: &str, name: &str) -> std::path::PathBuf {
        self.dir.path().join("run/tasks").join(id).join(name)
    }

    async fn account(&self) -> NetworkView {
        let op = NetOp::AddAccount {
            name: "Conta".to_owned().try_into().unwrap(),
            account: ACCOUNT.into(),
            token: SecretText(TOKEN.into()),
        };
        self.run(op).await.unwrap()
    }
}

fn route(host: &str, replace_dns: bool) -> NetOp {
    let service = Service {
        scheme: Scheme::Http,
        host: "192.168.1.50".to_owned().try_into().unwrap(),
        port: PortNumber::new(80).unwrap(),
    };
    NetOp::SaveRoute {
        route: RouteInput { tunnel: 1, host: host.to_owned().try_into().unwrap(), service, replace_dns },
    }
}

#[tokio::test]
async fn accounts_show_the_tunnels_that_can_be_adopted() {
    let lab = lab().await;
    let wrong = NetOp::AddAccount {
        name: "Conta".to_owned().try_into().unwrap(),
        account: ACCOUNT.into(),
        token: SecretText("outro-token".into()),
    };
    assert_eq!(lab.run(wrong).await.unwrap_err().code, NetErrorCode::CloudflareDenied);
    assert!(lab.net.view().unwrap().accounts.is_empty());

    let view = lab.account().await;
    assert_eq!(view.accounts[0].missing, Some(vec![]));
    assert_eq!(view.tunnels.len(), 2);
    assert!(view.tunnels.iter().all(|t| t.id.is_none()));

    let view = lab
        .run(NetOp::AdoptTunnel { account: 1, tunnel: TUNNEL.into(), place: TunnelPlace::Guest { vmid: 107 } })
        .await
        .unwrap();
    let adopted = view.tunnels.iter().find(|t| t.tunnel == TUNNEL).unwrap();
    assert_eq!(
        (adopted.id, adopted.state, adopted.place),
        (Some(1), TunnelState::Healthy, TunnelPlace::Guest { vmid: 107 })
    );
    assert_eq!(view.tunnels.len(), 2, "sem repetir o adotado");
    assert_eq!(lab.run(NetOp::RemoveAccount { id: 1 }).await.unwrap_err().code, NetErrorCode::TunnelInUse);
    let secrets = format!("{view:?}");
    assert!(!secrets.contains(TOKEN));
}

#[tokio::test]
async fn routes_create_dns_only_when_nothing_else_uses_the_name() {
    let lab = lab().await;
    lab.account().await;
    lab.run(NetOp::AdoptTunnel { account: 1, tunnel: TUNNEL.into(), place: TunnelPlace::Host }).await.unwrap();
    let view = lab.run(route("app.example.com", false)).await.unwrap();
    assert_eq!(lab.cf.state().dns("app.example.com"), [format!("CNAME {TUNNEL}.cfargotunnel.com")]);
    let routes = &view.tunnels.iter().find(|t| t.id == Some(1)).unwrap().routes;
    assert!(routes.iter().any(|r| r.host == "app.example.com" && r.service == "http://192.168.1.50:80"), "{routes:?}");

    lab.cf.state().add_record("example.com", "A", "outro.example.com", "198.51.100.9");
    let refused = lab.run(route("outro.example.com", false)).await.unwrap_err();
    assert_eq!(refused.code, NetErrorCode::DnsElsewhere);
    assert_eq!(lab.cf.state().dns("outro.example.com"), ["A 198.51.100.9"], "nada mudou");
    lab.run(route("outro.example.com", true)).await.unwrap();
    assert_eq!(lab.cf.state().dns("outro.example.com"), [format!("CNAME {TUNNEL}.cfargotunnel.com")]);
}

#[tokio::test]
async fn a_tunnel_is_removed_only_when_stopped_and_empty() {
    let lab = lab().await;
    lab.account().await;
    lab.run(NetOp::AdoptTunnel { account: 1, tunnel: TUNNEL.into(), place: TunnelPlace::Host }).await.unwrap();
    lab.run(route("app.example.com", false)).await.unwrap();
    let refused = lab.run(NetOp::RemoveTunnel { id: 1 }).await.unwrap_err();
    assert_eq!(refused, Refusal::with(NetErrorCode::TunnelInUse, "running"));
    lab.cf.state().tunnel(TUNNEL).status = "down".into();
    assert_eq!(
        lab.run(NetOp::RemoveTunnel { id: 1 }).await.unwrap_err(),
        Refusal::with(NetErrorCode::TunnelInUse, "routes")
    );
    lab.run(NetOp::RemoveRoute { tunnel: 1, host: "app.example.com".to_owned().try_into().unwrap() }).await.unwrap();
    let view = lab.run(NetOp::RemoveTunnel { id: 1 }).await.unwrap();
    assert!(!view.tunnels.iter().any(|t| t.tunnel == TUNNEL));
    assert!(lab.cf.state().tunnels.iter().all(|t| t.id != TUNNEL));
    lab.run(NetOp::RemoveAccount { id: 1 }).await.unwrap();

    lab.account().await;
    let view = lab
        .run(NetOp::CreateTunnel { account: 2, name: "novo".to_owned().try_into().unwrap(), vmid: Some(120) })
        .await
        .unwrap();
    let created = view.tunnels.iter().find(|t| t.name == "novo").unwrap();
    assert_eq!(created.place, TunnelPlace::Guest { vmid: 120 });
}

#[tokio::test]
async fn guest_tasks_run_one_at_a_time_and_report_back() {
    let lab = lab().await;
    lab.account().await;
    lab.run(NetOp::AdoptTunnel { account: 1, tunnel: TUNNEL.into(), place: TunnelPlace::Unknown }).await.unwrap();
    let task = lab.task(107, GuestTask::InstallCloudflared { tunnel: 1, replace: false }).await.unwrap();
    assert_eq!((task.vmid, task.state), (107, TaskState::Running));
    let params = std::fs::read_to_string(lab.task_file(&task.id, "params")).unwrap();
    assert!(
        params.contains("TASK=install_cloudflared\n") && params.contains(&format!("CF_TUNNEL={TUNNEL}\n")),
        "{params}"
    );
    assert!(params.contains("CF_TOKEN=") && params.contains("CF_REPLACE=0\n") && params.contains("VMID=107\n"));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(lab.task_file(&task.id, "params")).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(lab.host.with(|f| f.calls.contains(&"StartTask".to_owned())));
    assert_eq!(
        lab.net.view().unwrap().tunnels.iter().find(|t| t.id == Some(1)).unwrap().place,
        TunnelPlace::Guest { vmid: 107 }
    );

    assert_eq!(lab.task(107, GuestTask::RemoveCloudflared).await.unwrap_err().code, NetErrorCode::Busy);
    std::fs::write(lab.task_file(&task.id, "log"), "Instalando\nPronto\n").unwrap();
    assert_eq!(lab.show(&task.id).await.unwrap().state, TaskState::Running);
    std::fs::write(lab.task_file(&task.id, "result"), "ok\n").unwrap();
    let done = lab.show(&task.id).await.unwrap();
    assert_eq!((done.state, done.log), (TaskState::Done, vec!["Instalando".to_owned(), "Pronto".to_owned()]));

    let next = lab.task(107, GuestTask::RemoveCloudflared).await.unwrap();
    std::fs::write(lab.task_file(&next.id, "result"), "failed other_tunnel\n").unwrap();
    assert_eq!(lab.show(&next.id).await.unwrap_err().code, NetErrorCode::OtherTunnel);
    assert_eq!(lab.show("../../etc").await.unwrap_err().code, NetErrorCode::NotFound);
    assert_eq!(lab.task(7, GuestTask::RemoveCloudflared).await.unwrap_err().code, NetErrorCode::InvalidTarget);
}

#[tokio::test]
async fn a_guest_gets_its_own_tunnel_to_the_vps() {
    let lab = lab().await;
    let add = NetOp::AddVps {
        name: "Nuvem".to_owned().try_into().unwrap(),
        host: "vps.example.com".to_owned().try_into().unwrap(),
        port: PortNumber::new(22).unwrap(),
        user: "ubuntu".to_owned().try_into().unwrap(),
        key: SecretText("-----BEGIN OPENSSH PRIVATE KEY-----\nficticia\n".into()),
    };
    lab.run(add).await.unwrap();
    lab.run(NetOp::TrustHostKey { id: 1, key: helper::run::fingerprint(IDENTITY).unwrap() }).await.unwrap();
    lab.run(NetOp::InstallWireguard { id: 1 }).await.unwrap();
    let view = lab.run(NetOp::ConnectHost { id: 1 }).await.unwrap();
    let vps_key = lab.net.store().read(|v| v.get::<helper::store::Vps>(1)).unwrap().unwrap().config.wg_key.unwrap();
    assert_eq!(view.vps[0].peers.len(), 1);

    let task = lab.task(110, GuestTask::InstallWireguard { vps: 1 }).await.unwrap();
    let params = std::fs::read_to_string(lab.task_file(&task.id, "params")).unwrap();
    assert!(
        params.contains("WG_ADDRESS=10.10.0.3/24\n") && params.contains(&format!("WG_PEER_KEY={vps_key}\n")),
        "{params}"
    );
    assert!(params.contains("WG_ENDPOINT=vps.example.com:51820\n") && params.contains("WG_ALLOWED=10.10.0.0/24\n"));
    let conf = lab.vps.with(|f| f.confs["wg0"].clone());
    assert!(conf.contains("# CT 110") && conf.contains("AllowedIPs = 10.10.0.3/32"));
    let peers = lab.net.view().unwrap().vps[0].peers.clone();
    assert!(peers.iter().any(|p| p.role == PeerRole::Guest { vmid: 110 } && p.address == "10.10.0.3/32"));

    std::fs::write(lab.task_file(&task.id, "result"), "ok\n").unwrap();
    let again = lab.task(110, GuestTask::InstallWireguard { vps: 1 }).await.unwrap();
    let second = std::fs::read_to_string(lab.task_file(&again.id, "params")).unwrap();
    let key = |p: &str| p.lines().find(|l| l.starts_with("WG_PRIVATE_KEY=")).unwrap().to_owned();
    assert_eq!(key(&params), key(&second), "repetir conserta sem trocar a chave");
    assert_eq!(lab.net.view().unwrap().vps[0].peers.len(), 2);

    std::fs::write(lab.task_file(&again.id, "result"), "ok\n").unwrap();
    lab.task(110, GuestTask::RemoveWireguard).await.unwrap();
    assert!(!lab.vps.with(|f| f.confs["wg0"].clone()).contains("CT 110"));
    assert_eq!(lab.net.view().unwrap().vps[0].peers.len(), 1);
}

#[tokio::test]
async fn a_route_whose_dns_did_not_change_says_so_and_can_be_retried() {
    let lab = lab().await;
    lab.account().await;
    lab.run(NetOp::AdoptTunnel { account: 1, tunnel: TUNNEL.into(), place: TunnelPlace::Host }).await.unwrap();
    lab.cf.state().dns_access = cf_mock::Access::None;
    let refused = lab.run(route("app.example.com", false)).await.unwrap_err();
    assert_eq!(refused, Refusal::with(NetErrorCode::CloudflareDenied, "dns"));
    assert!(lab.cf.state().dns("app.example.com").is_empty());
    assert!(lab.cf.state().tunnel(TUNNEL).config.to_string().contains("app.example.com"), "o túnel já mudou");

    lab.cf.state().dns_access = cf_mock::Access::Write;
    let view = lab.run(route("app.example.com", false)).await.unwrap();
    assert_eq!(lab.cf.state().dns("app.example.com"), [format!("CNAME {TUNNEL}.cfargotunnel.com")]);
    let routes = &view.tunnels.iter().find(|t| t.id == Some(1)).unwrap().routes;
    assert_eq!(routes.iter().filter(|r| r.host == "app.example.com").count(), 1, "sem repetir");
}

#[tokio::test]
async fn removing_a_route_says_when_the_dns_record_stayed_behind() {
    let lab = lab().await;
    lab.account().await;
    lab.run(NetOp::AdoptTunnel { account: 1, tunnel: TUNNEL.into(), place: TunnelPlace::Host }).await.unwrap();
    lab.run(route("app.example.com", false)).await.unwrap();
    let remove = || NetOp::RemoveRoute { tunnel: 1, host: "app.example.com".to_owned().try_into().unwrap() };
    lab.cf.state().dns_access = cf_mock::Access::None;
    let refused = lab.run(remove()).await.unwrap_err();
    assert_eq!(refused, Refusal::with(NetErrorCode::CloudflareDenied, "dns_left"));
    assert!(!lab.cf.state().tunnel(TUNNEL).config.to_string().contains("app.example.com"), "o túnel já mudou");
    assert!(!lab.cf.state().dns("app.example.com").is_empty());

    lab.cf.state().dns_access = cf_mock::Access::Write;
    lab.run(remove()).await.unwrap();
    assert!(lab.cf.state().dns("app.example.com").is_empty(), "repetir apaga o que faltou");
}
