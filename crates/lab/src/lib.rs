//! Rede de mentira para testar os scripts de `helper::run` em um Linux de verdade.
//!
//! Cada [`Lab`] cria seus próprios network namespaces, ligados por pares veth e por WireGuard:
//!
//! ```text
//! inet 198.51.100.2 ── pub0 198.51.100.1  vps  up0 192.0.2.1 ── up0 192.0.2.2  host  lan0 192.0.2.65 ── lan 192.0.2.66
//!                                              up1 192.0.2.5 ── up0 192.0.2.6  wgp
//! WireGuard (wg0): vps 10.10.0.1, host 10.10.0.2, wgp 10.10.0.3
//! ```
//!
//! `wgp` é a máquina com WireGuard próprio (caminho direto); `lan`, a máquina na rede local do Proxmox
//! (caminho pelo servidor). O `ip netns exec` monta `/etc/netns/<nome>/{wireguard,iptables}` sobre
//! `/etc`, então os scripts gravam nas pastas do teste, e não nas do sistema.
//!
//! Exige root, `iptables`, `wireguard-tools` e `python3`, e que `/etc/wireguard` e `/etc/iptables`
//! existam. Só roda com `PROXHAVEN_LAB=1`; veja `build.rs`.

use std::fs;
use std::io::Write as _;
use std::net::Ipv4Addr;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use helper::run::{Local, Output, RunError, Runner, Script, State};
use network::wg::PrivateKey;
use network::{Chains, Forward, Iface, Owner, Path as Route, PortNumber, Protocol, Snapshot, apply_input};
use tempfile::TempDir;

/// Prazo de cada script.
pub const LIMIT: Duration = Duration::from_secs(30);

pub const ROLES: [&str; 5] = ["inet", "vps", "host", "wgp", "lan"];

/// Endereço público da VPS, visto da internet.
pub const VPS_PUBLIC: &str = "198.51.100.1";
pub const VPS_WG: Ipv4Addr = Ipv4Addr::new(10, 10, 0, 1);
pub const HOST_WG: Ipv4Addr = Ipv4Addr::new(10, 10, 0, 2);
pub const WGP_WG: Ipv4Addr = Ipv4Addr::new(10, 10, 0, 3);
pub const LAN_GUEST: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 66);

const SERVER: &str = r#"
import socket, sys, threading
port, reply = int(sys.argv[1]), sys.argv[2].encode()
def tcp():
    s = socket.socket()
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("0.0.0.0", port))
    s.listen(128)
    while True:
        c, _ = s.accept()
        try:
            c.recv(64)
            c.sendall(reply)
        finally:
            c.close()
def udp():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("0.0.0.0", port))
    while True:
        _, peer = s.recvfrom(64)
        s.sendto(reply, peer)
threading.Thread(target=tcp, daemon=True).start()
udp()
"#;

const CLIENT: &str = r#"
import socket, sys
proto, host, port = sys.argv[1], sys.argv[2], int(sys.argv[3])
s = socket.socket(socket.AF_INET, socket.SOCK_STREAM if proto == "tcp" else socket.SOCK_DGRAM)
s.settimeout(1)
try:
    s.connect((host, port))
    s.send(b"x")
    print(s.recv(64).decode())
except OSError:
    sys.exit(1)
"#;

/// Abre conexões TCP novas sem parar e conta as que falham. Imprime `ok falhas`.
const PROBE: &str = r#"
import socket, sys, time
host, port, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
ok = fail = 0
end = time.time() + seconds
while time.time() < end:
    try:
        s = socket.create_connection((host, port), timeout=1)
        s.send(b"x")
        if s.recv(64):
            ok += 1
        else:
            fail += 1
        s.close()
    except OSError:
        fail += 1
    time.sleep(0.002)
print(ok, fail)
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proto {
    Tcp,
    Udp,
}

pub struct Lab {
    tag: String,
    dir: TempDir,
    pub vps_key: PrivateKey,
    pub host_key: PrivateKey,
    pub wgp_key: PrivateKey,
}

/// Processo em segundo plano, encerrado ao sair de uso.
pub struct Background(Option<Child>);

impl Background {
    /// Espera terminar e devolve o stdout. Falha o teste se o processo falhar.
    pub fn finish(mut self) -> String {
        let child = self.0.take().expect("processo em segundo plano");
        let output = child.wait_with_output().expect("processo em segundo plano");
        assert!(output.status.success(), "processo em segundo plano falhou: {}", output.status);
        String::from_utf8_lossy(&output.stdout).into_owned()
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Lab {
    /// Cria a rede inteira e espera o WireGuard conectar. `tag` separa os testes que rodam juntos.
    pub fn new(tag: &str) -> Self {
        let uid = command(Command::new("id").arg("-u"));
        assert_eq!(uid.trim(), "0", "o laboratório exige root");
        for dir in ["/etc/wireguard", "/etc/iptables"] {
            assert!(Path::new(dir).is_dir(), "crie {dir}: o ip netns exec só monta sobre pastas que existem");
        }
        let lab = Self {
            tag: tag.to_owned(),
            dir: tempfile::tempdir().expect("pasta temporária"),
            vps_key: PrivateKey::random(),
            host_key: PrivateKey::random(),
            wgp_key: PrivateKey::random(),
        };
        lab.build();
        lab
    }

    pub fn ns(&self, role: &str) -> String {
        format!("pxh-{}-{role}", self.tag)
    }

    /// Pasta montada sobre `/etc` dentro do namespace.
    pub fn etc(&self, role: &str) -> PathBuf {
        Path::new("/etc/netns").join(self.ns(role))
    }

    fn build(&self) {
        for role in ROLES {
            let ns = self.ns(role);
            // Sobra de uma execução interrompida.
            let _ = Command::new("ip").args(["netns", "del", &ns]).stderr(Stdio::null()).status();
            command(Command::new("ip").args(["netns", "add", &ns]));
            self.sh(role, "ip link set lo up");
            for dir in ["wireguard", "iptables"] {
                fs::DirBuilder::new().recursive(true).mode(0o700).create(self.etc(role).join(dir)).expect("pasta");
            }
        }
        self.link(("inet", "eth0", "198.51.100.2/24"), ("vps", "pub0", "198.51.100.1/24"));
        self.link(("vps", "up0", "192.0.2.1/30"), ("host", "up0", "192.0.2.2/30"));
        self.link(("vps", "up1", "192.0.2.5/30"), ("wgp", "up0", "192.0.2.6/30"));
        self.link(("host", "lan0", "192.0.2.65/26"), ("lan", "eth0", "192.0.2.66/26"));
        for role in ["vps", "host"] {
            // Como em uma máquina de verdade: só passa o que as regras liberam.
            self.sh(role, "sysctl -qw net.ipv4.ip_forward=1 && iptables -w 5 -P FORWARD DROP");
        }
        let vps = format!(
            "[Interface]\nAddress = {VPS_WG}/24\nListenPort = 51820\nPrivateKey = {}\n\n\
             [Peer]\nPublicKey = {}\nAllowedIPs = {HOST_WG}/32\n\n[Peer]\nPublicKey = {}\nAllowedIPs = {WGP_WG}/32\n",
            self.vps_key.expose().as_str(),
            self.host_key.public(),
            self.wgp_key.public(),
        );
        self.write_conf("vps", &vps);
        self.write_conf("host", &self.host_conf());
        let wgp = format!(
            "[Interface]\nAddress = {WGP_WG}/24\nPrivateKey = {}\n\n\
             [Peer]\nPublicKey = {}\nEndpoint = 192.0.2.5:51820\nAllowedIPs = 10.10.0.0/24\nPersistentKeepalive = 1\n",
            self.wgp_key.expose().as_str(),
            self.vps_key.public(),
        );
        self.write_conf("wgp", &wgp);
        for role in ["vps", "host", "wgp"] {
            self.sh(role, "wg-quick up wg0");
        }
        for role in ["host", "wgp"] {
            self.wait(&format!("{role} conecta pelo WireGuard"), || {
                self.try_sh(role, &format!("ping -c 1 -W 1 {VPS_WG}")).is_ok()
            });
        }
    }

    /// Configuração do servidor Proxmox, no formato do `wg-quick`.
    pub fn host_conf(&self) -> String {
        format!(
            "[Interface]\nAddress = {HOST_WG}/24\nPrivateKey = {}\n\n\
             [Peer]\nPublicKey = {}\nEndpoint = 192.0.2.1:51820\nAllowedIPs = 10.10.0.0/24\nPersistentKeepalive = 1\n",
            self.host_key.expose().as_str(),
            self.vps_key.public(),
        )
    }

    fn write_conf(&self, role: &str, text: &str) {
        let path = self.etc(role).join("wireguard/wg0.conf");
        let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).expect("wg0.conf");
        file.write_all(text.as_bytes()).expect("wg0.conf");
    }

    /// Par veth entre dois namespaces, criado já dentro deles: nada passa pelo namespace do sistema.
    fn link(&self, a: (&str, &str, &str), b: (&str, &str, &str)) {
        let (a_ns, b_ns) = (self.ns(a.0), self.ns(b.0));
        command(
            Command::new("ip")
                .args(["-n", &a_ns, "link", "add", a.1, "type", "veth", "peer", "name", b.1])
                .args(["netns", &b_ns]),
        );
        for (role, iface, address) in [a, b] {
            self.sh(role, &format!("ip addr add {address} dev {iface} && ip link set {iface} up"));
        }
    }

    /// Executa no namespace e falha o teste se o comando falhar. Devolve o stdout.
    pub fn sh(&self, role: &str, script: &str) -> String {
        self.try_sh(role, script).unwrap_or_else(|error| panic!("{role}: {script}\n{error}"))
    }

    pub fn try_sh(&self, role: &str, script: &str) -> Result<String, String> {
        let output =
            Command::new("ip").args(["netns", "exec", &self.ns(role), "bash", "-c", script]).output().expect("ip");
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        if output.status.success() {
            Ok(stdout)
        } else {
            Err(format!("{}\n{stdout}{}", output.status, String::from_utf8_lossy(&output.stderr)))
        }
    }

    /// Repete até dar certo, por no máximo 20 segundos.
    pub fn wait(&self, what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "tempo esgotado: {what}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// `bash` que entra no namespace. A volta automática roda pelo systemd, fora dele, então o
    /// comando agendado também passa a entrar no namespace. O resto do script não muda.
    pub fn runner(&self, role: &str) -> Local {
        let shell = self.dir.path().join(format!("shell-{role}"));
        let text = format!(
            "#!/bin/bash\nip=$(command -v ip)\n\
             sed -e \"s#/bin/bash \\\"\\$rundir/rollback.sh\\\"#$ip netns exec {ns} &#\" | exec \"$ip\" netns exec {ns} /bin/bash \"$@\"\n",
            ns = self.ns(role)
        );
        fs::write(&shell, text).expect("shell");
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).expect("shell");
        Local { shell }
    }

    pub async fn run(&self, role: &str, script: Script) -> Result<Output, RunError> {
        self.runner(role).run(&script, LIMIT).await
    }

    /// Estado lido pelo script de verdade.
    pub async fn state(&self, role: &str) -> State {
        let output = self.run(role, Script::ReadState).await.expect("ReadState");
        State::parse(&output.stdout).expect("saída completa do ReadState")
    }

    pub fn snapshot(&self, role: &str) -> Snapshot {
        Snapshot::parse(&self.sh(role, "iptables-save"))
    }

    /// Recria as cadeias do ProxHaven e as liga, como na troca.
    pub async fn apply(&self, role: &str, chains: &Chains) {
        let now = Snapshot::parse(&self.state(role).await.rules.expect("iptables-save"));
        let input = apply_input(chains, &now, Some(Owner::ProxHaven));
        self.run(role, Script::ApplyChains(input)).await.expect("ApplyChains");
    }

    /// Cadeias `WGM-*` com o mesmo conteúdo, ligadas, como o WG Manager as deixa.
    pub async fn install_legacy(&self, role: &str, chains: &Chains) {
        let ours = network::restore_input(chains).replace("PXH-", "WGM-").replace("pxh:", "wgm:");
        self.run(role, Script::ApplyChains(ours)).await.expect("cadeias WGM");
        let hooks = network::hooks_input(&self.snapshot(role), Some(Owner::Legacy));
        self.run(role, Script::ApplyChains(hooks)).await.expect("ganchos WGM");
    }

    /// Servidor TCP e UDP que responde `reply` a qualquer pedido.
    pub fn serve(&self, role: &str, port: u16, reply: &str) -> Background {
        let child = Command::new("ip")
            .args(["netns", "exec", &self.ns(role), "python3", "-c", SERVER, &port.to_string(), reply])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .expect("python3");
        Background(Some(child))
    }

    /// Um pedido. `None` se não houver resposta em 1 segundo.
    pub fn ask(&self, role: &str, proto: Proto, host: &str, port: u16) -> Option<String> {
        let proto = if proto == Proto::Tcp { "tcp" } else { "udp" };
        let args = ["python3", "-c", CLIENT, proto, host, &port.to_string()];
        let script = args.iter().map(|arg| quote(arg)).collect::<Vec<_>>().join(" ");
        self.try_sh(role, &script).ok().map(|reply| reply.trim().to_owned())
    }

    /// Como [`Lab::ask`], esperando o servidor iniciar.
    pub fn ask_until(&self, role: &str, proto: Proto, host: &str, port: u16) -> String {
        let mut reply = None;
        self.wait(&format!("{proto:?} {host}:{port}"), || {
            reply = self.ask(role, proto, host, port);
            reply.is_some()
        });
        reply.unwrap_or_default()
    }

    /// Conexões TCP sem parar, por `seconds`. [`Background::finish`] devolve `ok falhas`.
    pub fn probe(&self, role: &str, host: &str, port: u16, seconds: u32) -> Background {
        let child = Command::new("ip")
            .args(["netns", "exec", &self.ns(role), "python3", "-c", PROBE, host, &port.to_string()])
            .arg(seconds.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("python3");
        Background(Some(child))
    }
}

impl Lab {
    /// `count` pings a cada 50 ms. [`Background::finish`] devolve quantos voltaram.
    pub fn probe_ping(&self, role: &str, to: Ipv4Addr, count: u32) -> Background {
        let script = format!("ping -q -c {count} -i 0.05 -W 1 {to} | awk '/received/ {{ print $4 }}'");
        let child = Command::new("ip")
            .args(["netns", "exec", &self.ns(role), "bash", "-c", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("ping");
        Background(Some(child))
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        for role in ROLES {
            let _ = Command::new("ip").args(["netns", "del", &self.ns(role)]).status();
            let _ = fs::remove_dir_all(self.etc(role));
        }
    }
}

pub fn iface(name: &str) -> Iface {
    Iface::try_from(name.to_owned()).expect("interface válida")
}

pub fn forward(id: i64, port: u16, path: Route, target: Ipv4Addr, target_port: u16) -> Forward {
    let port_number = |p| PortNumber::new(p).expect("porta válida");
    Forward {
        id,
        port: port_number(port),
        protocol: Protocol::Both,
        path,
        target,
        target_port: port_number(target_port),
        enabled: true,
    }
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn command(command: &mut Command) -> String {
    let output = command.output().expect("comando");
    assert!(output.status.success(), "{command:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).into_owned()
}
