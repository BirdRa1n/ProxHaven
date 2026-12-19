//! O serviço inteiro pelo socket, com programas do sistema de mentira.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use files::{FileCode, FileOp, FileReply};
use protocol::TicketWire;
use protocol::tools::{
    DockerOp, DockerReply, HostNet, HostNetOp, Place, ToolCode, ToolOp, ToolReply, ToolsClient, ToolsRequest,
    UpdateFailure, Updates, V4, V6,
};
use pve_client::{Login, PveClient, Secret};
use pve_mock::{MockPve, PASSWORD, TOTP, pem};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tools::{Config, hostnet, update};

const INTERFACES: &str = "\
auto lo
iface lo inet loopback

iface enp1s0 inet manual

auto vmbr0
iface vmbr0 inet static
\taddress 192.0.2.10/24
\tgateway 192.0.2.1
\tbridge-ports enp1s0
";

struct Fx {
    _dir: TempDir,
    root: PathBuf,
    mock: MockPve,
    client: ToolsClient,
    config: Config,
}

async fn fx() -> Fx {
    fx_with(|_| {}).await
}

async fn fx_with(change: impl FnOnce(&mut Config)) -> Fx {
    let mock = MockPve::start().await;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for name in ["bin", "state", "files"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    fs::write(root.join("cert.pem"), pem(&mock.leaf_der())).unwrap();
    fs::write(root.join("interfaces"), INTERFACES).unwrap();
    fs::write(root.join("hosts"), "127.0.0.1 localhost\n192.0.2.10 pve\n").unwrap();
    let log = root.join("log");
    let script = |name: &str, body: &str| {
        let path = root.join("bin").join(name);
        fs::write(&path, format!("#!/bin/sh\necho \"{name} $*\" >> '{}'\n{body}\n", log.display())).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    // 201 está ligado; o resto, não.
    script("lxc-info", "[ \"$2\" = 201 ] && echo 4242 || exit 1");
    // Roda o roteiro de verdade, com o `docker` de mentira abaixo no lugar do container.
    script("pct", "shift 3; exec \"$@\"");
    script("docker", include_str!("docker.sh"));
    script(
        "ip",
        "case \"$*\" in *master*) echo '[{\"ifname\":\"veth201i0\"}]';; *route*) echo '[{\"dev\":\"vmbr0\"}]';; *) echo '[{\"ifname\":\"vmbr0\",\"flags\":[\"LOWER_UP\"],\"address\":\"02:00:00:00:00:01\",\"addr_info\":[{\"local\":\"192.0.2.10\",\"prefixlen\":24,\"scope\":\"global\"},{\"local\":\"fe80::1\",\"prefixlen\":64,\"scope\":\"link\"}],\"stats64\":{\"rx\":{\"bytes\":10},\"tx\":{\"bytes\":20}}}]';; esac",
    );
    script("dpkg-deb", "echo proxhaven 99.0.0-1 amd64");
    script("apt-get", &format!("[ ! -e '{}' ] || {{ echo 'E: broken' >&2; exit 100; }}", root.join("fail").display()));
    script("systemctl", "");
    script("timeout", "shift; exec \"$@\"");
    let fail = root.join("fail");
    script(
        "systemd-run",
        &format!(
            "case \"$*\" in *ifreload*) [ ! -e '{}' ] || {{ echo 'error: vmbr0' >&2; exit 1; }};; esac",
            fail.display()
        ),
    );

    let uid = fs::metadata(&root).unwrap().uid();
    let mut config =
        Config::installed(root.join("s.sock"), uid, mock.url(), env!("CARGO_BIN_EXE_proxhaven-tools").into());
    config.certificates = vec![root.join("none.pem"), root.join("cert.pem")];
    config.path = format!("{}:/usr/bin:/bin", root.join("bin").display());
    config.interfaces = root.join("interfaces");
    config.hosts = root.join("hosts");
    config.state_dir = root.join("state");
    // Ninguém atende aqui: só os testes de atualização publicam versões.
    config.releases_url = "http://127.0.0.1:9/releases".parse().unwrap();
    change(&mut config);
    let listener = tools::bind(&config).unwrap();
    tokio::spawn(tools::serve(listener, config.clone()));
    Fx { _dir: dir, client: ToolsClient::new(config.socket.clone()), root, mock, config }
}

impl Fx {
    async fn auth(&self, user: &str, realm: &str) -> TicketWire {
        let pve = PveClient::new(self.mock.url(), self.mock.leaf_der()).unwrap();
        let ticket = match pve.login(user, realm, &Secret::new(PASSWORD)).await.unwrap() {
            Login::Done(ticket) => ticket,
            Login::NeedsTfa(pending) => pve.login_totp(&pending, TOTP).await.unwrap(),
        };
        let (secret, csrf) = ticket.secrets();
        TicketWire { userid: ticket.userid.clone(), ticket: secret.expose().into(), csrf: csrf.expose().into() }
    }

    async fn send(&self, auth: TicketWire, op: ToolOp, body: &[u8]) -> (ToolReply, Vec<u8>) {
        let (reply, mut rest) = self.client.call(&ToolsRequest { auth, op }, body).await.unwrap();
        let mut content = Vec::new();
        rest.read_to_end(&mut content).await.unwrap();
        (reply, content)
    }

    async fn root(&self, op: ToolOp) -> ToolReply {
        self.send(self.auth("root", "pam").await, op, b"").await.0
    }

    async fn admin(&self, op: ToolOp) -> ToolReply {
        self.send(self.auth("admin", "pve").await, op, b"").await.0
    }

    async fn net(&self, op: HostNetOp) -> Result<HostNet, (ToolCode, Option<String>)> {
        match self.root(ToolOp::HostNet { op }).await {
            ToolReply::HostNet(net) => Ok(net),
            ToolReply::Refused { code, detail } => Err((code, detail)),
            other => panic!("{other:?}"),
        }
    }

    async fn change(&self, address: &str) -> Result<HostNet, (ToolCode, Option<String>)> {
        let revision = self.net(HostNetOp::Show).await.unwrap().revision;
        let v4 = V4::Static { address: address.parse().unwrap(), gateway: None };
        self.net(HostNetOp::Apply { revision, name: "vmbr0".into(), enabled: true, v4, v6: V6::Off }).await
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.root.join(name)).unwrap_or_default()
    }

    fn path(&self, name: &str) -> String {
        self.root.join(name).to_str().unwrap().to_owned()
    }
}

/// GitHub de mentira: a lista de versões em `/releases` e o pacote em qualquer outro endereço.
async fn github(digest_of: &'static [u8], package: &'static [u8]) -> (Arc<Mutex<Vec<String>>>, String) {
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, digest_of);
    let digest: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    let list = serde_json::json!([{
        "tag_name": "v99.0.0", "body": "### Added\n- Nothing", "published_at": "2030-01-01T00:00:00Z",
        "assets": [{ "name": "proxhaven_99.0.0-1_amd64.deb", "digest": format!("sha256:{digest}") }],
    }]);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = vec![0; 4096];
            let size = stream.read(&mut request).await.unwrap();
            let path = String::from_utf8_lossy(&request[..size]).split(' ').nth(1).unwrap_or_default().to_owned();
            let body = if path == "/releases" { list.to_string().into_bytes() } else { package.to_vec() };
            log.lock().unwrap().push(path);
            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
            stream.write_all(&[head.as_bytes(), &body].concat()).await.unwrap();
        }
    });
    (asked, base)
}

fn from_github(base: String) -> impl FnOnce(&mut Config) {
    move |config| {
        config.releases_url = format!("{base}/releases").parse().unwrap();
        config.downloads_url = format!("{base}/download/").parse().unwrap();
    }
}

fn updates(reply: ToolReply) -> Updates {
    let ToolReply::Updates(updates) = reply else { panic!("{reply:?}") };
    updates
}

async fn eventually(mut done: impl AsyncFnMut() -> bool) {
    for _ in 0..200 {
        if done().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("não aconteceu a tempo");
}

fn refused(code: ToolCode) -> ToolReply {
    ToolReply::Refused { code, detail: None }
}

fn host(op: FileOp) -> ToolOp {
    ToolOp::Files { place: Place::Host, op }
}

#[tokio::test]
async fn each_area_checks_who_is_asking() {
    let fx = fx().await;
    let list = || host(FileOp::List { path: fx.path("files") });
    assert_eq!(fx.admin(list()).await, refused(ToolCode::RootOnly));
    assert_eq!(fx.admin(ToolOp::HostNet { op: HostNetOp::Show }).await, refused(ToolCode::RootOnly));
    assert!(matches!(fx.root(list()).await, ToolReply::Files(FileReply::Folder { .. })));
    let show = || ToolOp::Docker { vmid: 201, op: DockerOp::Show };
    let viewer = fx.auth("viewer", "pve").await;
    assert_eq!(fx.send(viewer, show(), b"").await.0, refused(ToolCode::Forbidden));
    assert!(matches!(fx.admin(show()).await, ToolReply::Docker(_)));
}

#[tokio::test]
async fn only_the_allowed_user_reaches_the_socket() {
    let fx = fx().await;
    let socket = fs::metadata(&fx.config.socket).unwrap();
    // O dono basta: o serviço não precisa do grupo da web, que o `pct` recusaria.
    assert_eq!((socket.uid(), socket.permissions().mode() & 0o777), (fx.config.allowed_uid, 0o600));
}

#[tokio::test]
async fn claiming_to_be_root_is_not_enough() {
    let fx = fx().await;
    let mut auth = fx.auth("admin", "pve").await;
    auth.userid = "root@pam".into();
    let op = host(FileOp::List { path: "/".into() });
    assert_eq!(fx.send(auth.clone(), op.clone(), b"").await.0, refused(ToolCode::Forbidden));
    auth.ticket = auth.ticket.replace("admin@pve", "root@pam");
    assert_eq!(fx.send(auth, op, b"").await.0, refused(ToolCode::Forbidden), "assinatura não confere");
}

#[tokio::test]
async fn files_go_up_and_come_down() {
    let fx = fx().await;
    let body: Vec<u8> = (0..3_000_000_u32).map(|n| n as u8).collect();
    let upload = || {
        host(FileOp::Upload {
            dir: fx.path("files"),
            name: "a.bin".into(),
            upload: "0".repeat(32),
            offset: 0,
            size: 3_000_000,
            replace: false,
        })
    };
    let root = fx.auth("root", "pam").await;
    let (reply, _) = fx.send(root.clone(), upload(), &body).await;
    assert_eq!(reply, ToolReply::Files(FileReply::Uploaded { received: 3_000_000, done: true }));
    let (reply, content) = fx.send(root.clone(), host(FileOp::Download { path: fx.path("files/a.bin") }), b"").await;
    assert_eq!(reply, ToolReply::Files(FileReply::Content { name: "a.bin".into(), size: 3_000_000 }));
    assert!(content == body, "conteúdo diferente");
    // Recusa antes de ler o conteúdo: a resposta tem de chegar mesmo assim.
    let (reply, _) = fx.send(root, upload(), &body).await;
    assert_eq!(reply, refused(ToolCode::File(FileCode::Exists)));
}

#[tokio::test]
async fn a_stopped_container_is_refused() {
    let fx = fx().await;
    let op = ToolOp::Files { place: Place::Guest(202), op: FileOp::List { path: "/".into() } };
    assert_eq!(fx.admin(op).await, refused(ToolCode::GuestStopped));
    let op = ToolOp::Docker { vmid: 202, op: DockerOp::Show };
    assert_eq!(fx.admin(op).await, refused(ToolCode::GuestStopped));
}

async fn docker(fx: &Fx, op: DockerOp) -> Result<DockerReply, (ToolCode, Option<String>)> {
    match fx.admin(ToolOp::Docker { vmid: 201, op }).await {
        ToolReply::Docker(reply) => Ok(reply),
        ToolReply::Refused { code, detail } => Err((code, detail)),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn docker_is_read_and_changed() {
    let fx = fx().await;
    let DockerReply::Overview { version, containers, images, disk } = docker(&fx, DockerOp::Show).await.unwrap() else {
        panic!()
    };
    assert_eq!((version.as_str(), containers.len(), images.len(), disk.len()), ("29.1.0", 2, 2, 1));
    assert_eq!((containers[0].health.as_deref(), containers[0].project.as_deref()), (Some("healthy"), Some("site")));
    assert_eq!((containers[1].health.as_deref(), containers[1].project.as_deref()), (None, None));
    assert_eq!((images[0].name.as_deref(), images[0].used_by), (Some("nginx:1"), 2));
    assert_eq!((images[1].name.as_deref(), images[1].used_by), (None, 0));

    let DockerReply::Stats { containers } = docker(&fx, DockerOp::Stats).await.unwrap() else { panic!() };
    assert_eq!((containers[0].cpu, containers[0].memory_percent), (12.5, 1.16));
    let id = "0123456789ab".to_owned();
    let DockerReply::Logs { text } = docker(&fx, DockerOp::Logs { id: id.clone() }).await.unwrap() else { panic!() };
    assert_eq!(text, "vermelho\nfim");
    assert_eq!(docker(&fx, DockerOp::Restart { id }).await, Ok(DockerReply::Done));
    assert!(fx.read("log").contains("docker restart 0123456789ab"));
    assert_eq!(docker(&fx, DockerOp::Prune).await, Ok(DockerReply::Pruned { freed: "1.2GB".into() }));
    let used = docker(&fx, DockerOp::RemoveImage { id: "nginx:1".into() }).await.unwrap_err();
    assert_eq!(used, (ToolCode::DockerFailed, Some("image is being used".into())));
    let bad = docker(&fx, DockerOp::Stop { id: "--all".into() }).await.unwrap_err();
    assert_eq!(bad.0, ToolCode::BadRequest);
}

#[tokio::test]
async fn an_image_is_pulled_in_the_background() {
    let fx = fx().await;
    assert_eq!(docker(&fx, DockerOp::Progress).await, Ok(DockerReply::Progress { pull: None }));
    assert_eq!(docker(&fx, DockerOp::Pull { image: "nginx:1".into() }).await, Ok(DockerReply::Done));
    let again = docker(&fx, DockerOp::Pull { image: "outra".into() }).await.unwrap_err();
    assert_eq!(again.0, ToolCode::DockerBusy);
    for _ in 0..100 {
        if let Ok(DockerReply::Progress { pull: Some(pull) }) = docker(&fx, DockerOp::Progress).await
            && !pull.running
        {
            assert_eq!((pull.ok, pull.last.as_str()), (Some(true), "Status: up to date"));
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("o download não terminou");
}

#[tokio::test]
async fn a_confirmed_change_stays() {
    let fx = fx().await;
    let net = fx.change("192.0.2.20/24").await.unwrap();
    assert!(net.undo_at.is_some() && net.trying.as_deref() == Some("vmbr0"));
    assert!(net.interfaces[1].main && net.interfaces[1].up);
    assert!(fx.read("interfaces").contains("address 192.0.2.20/24"));
    assert!(fx.read("hosts").contains("192.0.2.20 pve"), "{}", fx.read("hosts"));
    let log = fx.read("log");
    let (armed, applied) = (log.find(" undo ").unwrap(), log.find("ifreload").unwrap());
    assert!(armed < applied, "a volta é marcada antes de mudar");
    let id = log[armed..].split(' ').nth(2).unwrap().to_owned();

    assert_eq!(fx.change("192.0.2.30/24").await.unwrap_err().0, ToolCode::NetPending);
    assert_eq!(fx.net(HostNetOp::Confirm).await.unwrap().undo_at, None);
    assert!(!hostnet::undo(&fx.config, &id).await.unwrap(), "confirmada não volta");
    assert!(fx.read("interfaces").contains("192.0.2.20/24"));
    assert_eq!(fx.net(HostNetOp::Confirm).await.unwrap_err().0, ToolCode::NetExpired);
}

#[tokio::test]
async fn an_unconfirmed_change_comes_back() {
    let fx = fx().await;
    fx.change("192.0.2.20/24").await.unwrap();
    let log = fx.read("log");
    let id = log[log.find(" undo ").unwrap()..].split(' ').nth(2).unwrap().to_owned();
    assert!(!hostnet::undo(&fx.config, "outra").await.unwrap());
    assert!(hostnet::undo(&fx.config, &id).await.unwrap());
    assert_eq!(fx.read("interfaces"), INTERFACES);
    assert!(fx.read("hosts").contains("192.0.2.10 pve"));
    assert_eq!(fx.net(HostNetOp::Confirm).await.unwrap_err().0, ToolCode::NetExpired);
}

#[tokio::test]
async fn a_restart_during_the_test_brings_the_old_network() {
    let fx = fx().await;
    assert!(!hostnet::restore_at_boot(&fx.config).unwrap());
    fx.change("192.0.2.20/24").await.unwrap();
    assert!(hostnet::restore_at_boot(&fx.config).unwrap());
    assert_eq!(fx.read("interfaces"), INTERFACES);
}

#[tokio::test]
async fn a_change_that_fails_is_undone_at_once() {
    let fx = fx().await;
    fs::write(fx.root.join("fail"), "").unwrap();
    let refusal = fx.change("192.0.2.20/24").await.unwrap_err();
    assert_eq!(refusal, (ToolCode::NetFailed, Some("error: vmbr0".into())));
    assert_eq!(fx.read("interfaces"), INTERFACES);
    assert_eq!(fx.net(HostNetOp::Show).await.unwrap().undo_at, None);
}

#[tokio::test]
async fn refuses_to_change_over_something_else() {
    let fx = fx().await;
    let apply = |revision: &str| HostNetOp::Apply {
        revision: revision.into(),
        name: "vmbr0".into(),
        enabled: true,
        v4: V4::Dhcp,
        v6: V6::Off,
    };
    assert_eq!(fx.net(apply("velha")).await.unwrap_err().0, ToolCode::NetChanged);
    fs::write(fx.root.join("interfaces.new"), "").unwrap();
    let net = fx.net(HostNetOp::Show).await.unwrap();
    assert!(net.pending_elsewhere);
    assert_eq!(fx.net(apply(&net.revision)).await.unwrap_err().0, ToolCode::NetPending);
    fs::remove_file(fx.root.join("interfaces.new")).unwrap();
    assert_eq!(fx.change("192.0.2.0/24").await.unwrap_err(), (ToolCode::NetInvalid, Some("address".into())));
}

#[tokio::test]
async fn a_bridge_in_use_is_not_turned_off() {
    let fx = fx().await;
    let text = format!("{INTERFACES}\nauto enp2s0\niface enp2s0 inet dhcp\n");
    fs::write(fx.root.join("interfaces"), text).unwrap();
    let revision = fx.net(HostNetOp::Show).await.unwrap().revision;
    let off = |name: &str, v4| HostNetOp::Apply {
        revision: revision.clone(),
        name: name.into(),
        enabled: false,
        v4,
        v6: V6::Off,
    };
    let fixed = V4::Static { address: "192.0.2.10/24".parse().unwrap(), gateway: Some("192.0.2.1".parse().unwrap()) };
    assert_eq!(fx.net(off("vmbr0", fixed)).await.unwrap_err(), (ToolCode::NetInvalid, Some("in_use".into())));
    let net = fx.net(off("enp2s0", V4::Dhcp)).await.unwrap();
    assert!(!net.interfaces[2].enabled);
    assert!(fx.read("log").contains("ifdown enp2s0"));
}

#[tokio::test]
async fn a_new_release_is_offered_checked_and_handed_to_its_own_unit() {
    let (asked, base) = github(b"pacote", b"pacote").await;
    let fx = fx_with(from_github(base)).await;
    let seen = updates(fx.admin(ToolOp::Updates).await);
    assert_eq!((seen.current.as_str(), seen.installing, seen.failed), (env!("CARGO_PKG_VERSION"), None, None));
    let offered: Vec<_> = seen.releases.iter().map(|r| (r.version.as_str(), r.notes.as_str())).collect();
    assert_eq!(offered, [("99.0.0", "### Added\n- Nothing")]);
    fx.admin(ToolOp::Updates).await;
    assert_eq!(asked.lock().unwrap().len(), 1, "a resposta fica guardada");

    let viewer = fx.auth("viewer", "pve").await;
    let update = |version: &str| ToolOp::Update { version: version.into() };
    assert_eq!(fx.send(viewer, update("99.0.0"), b"").await.0, refused(ToolCode::Forbidden));
    assert_eq!(fx.admin(update("99.0.0")).await, refused(ToolCode::RootOnly));
    assert_eq!(fx.root(update("98.0.0")).await, refused(ToolCode::UpdateChanged));
    assert_eq!(updates(fx.root(update("99.0.0")).await).installing.as_deref(), Some("99.0.0"));
    assert_eq!(fx.root(update("99.0.0")).await, refused(ToolCode::UpdateBusy));
    eventually(async || fx.read("log").contains("--unit=proxhaven-update")).await;
    assert!(fx.read("log").contains("update 99.0.0"));
    assert_eq!(asked.lock().unwrap().last().unwrap(), "/download/v99.0.0/proxhaven_99.0.0-1_amd64.deb");
    assert_eq!(fx.read("state/update/proxhaven_99.0.0-1_amd64.deb"), "pacote");
}

#[tokio::test]
async fn a_package_that_does_not_match_is_never_installed() {
    let (_, base) = github(b"pacote", b"outro").await;
    let fx = fx_with(from_github(base)).await;
    fx.root(ToolOp::Update { version: "99.0.0".into() }).await;
    let expected = UpdateFailure { version: "99.0.0".into(), detail: "sha256".into() };
    eventually(async || updates(fx.admin(ToolOp::Updates).await).failed.as_ref() == Some(&expected)).await;
    assert_eq!(updates(fx.admin(ToolOp::Updates).await).installing, None);
    assert!(!fx.read("log").contains("systemd-run"));
    assert!(!fx.root.join("state/update/proxhaven_99.0.0-1_amd64.deb").exists());
}

#[tokio::test]
async fn a_refused_installation_is_shown_and_can_be_tried_again() {
    let (_, base) = github(b"pacote", b"pacote").await;
    let fx = fx_with(from_github(base)).await;
    let start = || ToolOp::Update { version: "99.0.0".into() };
    fx.root(start()).await;
    eventually(async || fx.read("log").contains("--unit=proxhaven-update")).await;
    fs::write(fx.root.join("fail"), "").unwrap();
    assert_eq!(update::install(&fx.config, "99.0.0").await, Ok(false));
    let seen = updates(fx.admin(ToolOp::Updates).await);
    assert_eq!(seen.installing, None);
    assert_eq!(seen.failed, Some(UpdateFailure { version: "99.0.0".into(), detail: "E: broken".into() }));

    let again = updates(fx.root(start()).await);
    assert_eq!((again.installing.as_deref(), again.failed), (Some("99.0.0"), None));
    fs::remove_file(fx.root.join("fail")).unwrap();
    assert_eq!(update::install(&fx.config, "99.0.0").await, Ok(true));
}

#[tokio::test]
async fn no_update_without_github_or_during_a_network_test() {
    let fx = fx().await;
    assert_eq!(fx.admin(ToolOp::Updates).await, refused(ToolCode::UpdateOffline));
    fx.change("192.0.2.20/24").await.unwrap();
    assert_eq!(fx.root(ToolOp::Update { version: "99.0.0".into() }).await, refused(ToolCode::NetPending));
}
