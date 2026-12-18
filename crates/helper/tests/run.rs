use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use helper::run::{
    LegacyAction, Local, Output, RunError, Runner, Script, Ssh, State, TaskId, backup_files, disarmed, fingerprint,
    persisted,
};
use network::PortNumber;
use pve_client::Secret;
use tempfile::TempDir;

const LIMIT: Duration = Duration::from_secs(20);
const KEY: &str = "-----BEGIN CHAVE FICTICIA-----\nc2VncmVkbw\n-----END CHAVE FICTICIA-----";
const HOST_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4f";
const RULES: &str = "*nat\n:PXH-PRE - [0:0]\n-A PXH-PRE -p tcp --dport 8010 -m comment --comment \"pxh:1\" -j DNAT --to-destination 192.0.2.5:80\nCOMMIT\n";

/// Grava um executável por outro processo: no Linux, um descritor de escrita herdado por um teste
/// paralelo impediria a execução.
fn program(path: &Path, body: &str) {
    let mut child = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
    assert!(child.wait().unwrap().success());
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

// ── ssh ──────────────────────────────────────────────────────────────────────────────────────

/// `ssh` falso: anota o que recebeu em `seen/` e termina como o teste pedir.
struct FakeSsh {
    dir: TempDir,
    ssh: Ssh,
}

impl FakeSsh {
    fn new(host_key: Option<&str>, ending: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("seen");
        fs::create_dir(&seen).unwrap();
        let body = format!(
            r#"#!/bin/sh
seen='{}'
printf '%s\n' "$@" > "$seen/args"
for arg; do
  case "$arg" in UserKnownHostsFile=*) known="${{arg#*=}}" ;; esac
  [ "$last" = -i ] && key="$arg"
  last="$arg"
done
[ -n "$key" ] && cp -p "$key" "$seen/key" && cp -p "$known" "$seen/known"
echo "$key" > "$seen/key_path"
{ending}
"#,
            seen.display()
        );
        program(&dir.path().join("ssh"), &body);
        let ssh = Ssh {
            program: dir.path().join("ssh"),
            host: "vps.example.com".to_owned().try_into().unwrap(),
            port: PortNumber::new(2222).unwrap(),
            user: "admin".to_owned().try_into().unwrap(),
            key: Secret::new(KEY),
            host_key: host_key.map(Into::into),
            runtime_dir: dir.path().join("run"),
        };
        Self { dir, ssh }
    }

    fn seen(&self, name: &str) -> PathBuf {
        self.dir.path().join("seen").join(name)
    }

    /// Nada pode sobrar na pasta de trabalho, qualquer que seja o fim.
    fn assert_clean(&self) {
        let left: Vec<_> = fs::read_dir(self.dir.path().join("run")).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");
    }
}

#[tokio::test]
async fn ssh_sends_the_script_by_stdin_and_hides_the_key() {
    let fake = FakeSsh::new(Some(HOST_KEY), "cat > \"$seen/stdin\"; echo pronto");
    let output = fake.ssh.run(&Script::ApplyChains(RULES.into()), LIMIT).await.unwrap();
    assert_eq!(output.stdout, "pronto\n");

    let args = read(fake.seen("args"));
    assert!(!args.contains("CHAVE") && !args.contains("iptables"), "{args}");
    assert!(args.ends_with("--\nvps.example.com\nsudo -n /bin/bash -s\n"), "{args}");
    for expected in ["-F\n/dev/null", "-p\n2222", "-l\nadmin", "BatchMode=yes", "StrictHostKeyChecking=yes"] {
        assert!(args.contains(expected), "falta {expected} em {args}");
    }
    assert!(read(fake.seen("stdin")).contains(RULES));

    assert_eq!(read(fake.seen("key")), format!("{KEY}\n"));
    assert_eq!(fs::metadata(fake.seen("key")).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(read(fake.seen("known")).ends_with(&format!(" {HOST_KEY}\n")));
    assert_eq!(fs::metadata(&fake.ssh.runtime_dir).unwrap().permissions().mode() & 0o777, 0o700);
    fake.assert_clean();
}

#[tokio::test]
async fn ssh_as_root_does_not_need_sudo() {
    let mut fake = FakeSsh::new(Some(HOST_KEY), "cat > /dev/null");
    fake.ssh.user = "root".to_owned().try_into().unwrap();
    fake.ssh.run(&Script::Persist, LIMIT).await.unwrap();
    assert!(read(fake.seen("args")).ends_with("--\nvps.example.com\n/bin/bash -s\n"));
}

#[tokio::test]
async fn ssh_removes_the_key_when_time_runs_out() {
    let fake = FakeSsh::new(Some(HOST_KEY), "exec sleep 30");
    let result = fake.ssh.run(&Script::ReadState, Duration::from_secs(1)).await;
    assert!(matches!(result, Err(RunError::Timeout)), "{result:?}");
    assert!(!read(fake.seen("key_path")).trim().is_empty());
    fake.assert_clean();
}

#[tokio::test]
async fn ssh_failures_have_their_own_reason() {
    let run = async |ending: &str| {
        let fake = FakeSsh::new(Some(HOST_KEY), ending);
        let error = fake.ssh.run(&Script::ReadState, LIMIT).await.unwrap_err();
        fake.assert_clean();
        error
    };
    let changed = "echo 'WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!' >&2; exit 255";
    assert!(matches!(run(changed).await, RunError::HostKeyChanged));
    assert!(matches!(run("echo 'Host key verification failed.' >&2; exit 255").await, RunError::HostKeyChanged));
    let denied = "echo 'admin@vps.example.com: Permission denied (publickey).' >&2; exit 255";
    assert!(matches!(run(denied).await, RunError::Denied));
    assert!(matches!(run("echo 'sudo: a password is required' >&2; exit 1").await, RunError::Denied));
    assert!(matches!(run("echo 'connect: Connection timed out' >&2; exit 255").await, RunError::Unreachable));
    let warning = "echo 'sudo: unable to resolve host vps' >&2; exit 1";
    assert!(matches!(run(warning).await, RunError::Failed(_)));
    let failed = run("echo ruim >&2; exit 3").await;
    assert!(matches!(&failed, RunError::Failed(Output { code: 3, stderr, .. }) if stderr == "ruim\n"), "{failed:?}");
}

/// Sem identidade confirmada, só a apresentação acontece: sem chave do usuário e sem script.
#[tokio::test]
async fn ssh_without_a_trusted_identity_only_reads_it() {
    let ending = format!("cat > \"$seen/stdin\"; echo \"proxhaven {HOST_KEY}\" > \"$known\"; exit 255");
    let fake = FakeSsh::new(None, &ending);
    let result = fake.ssh.run(&Script::Persist, LIMIT).await;
    assert!(matches!(&result, Err(RunError::HostKeyUnknown { key }) if key == HOST_KEY), "{result:?}");
    assert_eq!(read(fake.seen("stdin")), "");
    assert_eq!(read(fake.seen("key_path")), "\n");
    let args = read(fake.seen("args"));
    assert!(!args.contains("bash") && args.contains("PreferredAuthentications=none"), "{args}");
    fake.assert_clean();

    let silent = FakeSsh::new(None, "exit 255");
    assert!(matches!(silent.ssh.run(&Script::Persist, LIMIT).await, Err(RunError::Unreachable)));
}

/// Um texto com quebra de linha poderia acrescentar outra identidade confiável.
#[tokio::test]
async fn ssh_never_trusts_a_malformed_identity() {
    for bad in ["", "ssh-ed25519", "ssh-ed25519 AAAA\n* ssh-ed25519 BBBB", "ssh-ed25519 AA;AA"] {
        let fake = FakeSsh::new(Some(bad), "cat > \"$seen/stdin\"; exit 255");
        assert!(fake.ssh.run(&Script::Persist, LIMIT).await.is_err());
        assert_eq!(read(fake.seen("stdin")), "", "{bad:?}");
    }
}

#[test]
fn fingerprint_matches_ssh_keygen() {
    assert_eq!(fingerprint(HOST_KEY).as_deref(), Some("SHA256:ZkAslGjFiUHdGf/WUL8rQvkib4PTvQatUV0OUQSncCA"));
    assert_eq!(fingerprint("ssh-ed25519 ???"), None);
    assert_eq!(fingerprint("texto"), None);
}

// ── Scripts ──────────────────────────────────────────────────────────────────────────────────

/// Servidor falso: os programas de `bin/` vêm antes dos do sistema, e `/etc/iptables` é uma pasta do teste.
struct FakeHost {
    dir: TempDir,
    local: Local,
}

impl FakeHost {
    fn new(programs: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().display();
        fs::create_dir(dir.path().join("bin")).unwrap();
        for (name, body) in programs {
            program(&dir.path().join("bin").join(name), &format!("#!/bin/bash\nroot='{root}'\n{body}\n"));
        }
        let shell = format!(
            "#!/bin/bash\nPATH='{root}/bin':/usr/bin:/bin\nsed -e 's#/etc/iptables#{root}/iptables#g' -e 's#/etc/wireguard#{root}/wireguard#g' -e 's#/etc/sysctl.d#{root}/sysctl#g' -e 's#/run/proxhaven-helper#{root}/run#g' | /bin/bash \"$@\"\n"
        );
        program(&dir.path().join("shell"), &shell);
        let local = Local { shell: dir.path().join("shell") };
        Self { dir, local }
    }

    async fn run(&self, script: Script) -> Result<Output, RunError> {
        self.local.run(&script, LIMIT).await
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
}

const READABLE: [(&str, &str); 5] = [
    ("iptables-save", "printf '*nat\\n-A PREROUTING -j PXH-PRE\\nCOMMIT\\n'"),
    ("ss", "[ \"$*\" = -Htulnp ] && echo 'tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:*'"),
    (
        "wg",
        "[ \"$*\" = 'show all dump' ] || exit 1
printf 'wg0\\tPRIVADA\\tPUBLICA\\t51820\\toff\\n'
printf 'wg0\\tPAR\\tCOMPARTILHADA\\t192.0.2.9:4000\\t10.9.0.2/32\\t1700000000\\t10\\t20\\t25\\n'",
    ),
    (
        "ip",
        "case \"$*\" in
'-4 -o addr') echo '2: ens3 inet 192.0.2.10/24 scope global ens3' ;;
'-4 route show default') echo 'default via 192.0.2.1 dev ens3' ;;
'-4 neigh') echo '192.0.2.41 dev ens3 lladdr bc:24:11:00:00:01 REACHABLE' ;;
*) exit 1 ;;
esac",
    ),
    ("cat", "[ \"$*\" = /proc/sys/net/ipv4/ip_forward ] && echo 1"),
];

#[tokio::test]
async fn read_state_separates_each_section_without_secrets() {
    let host = FakeHost::new(&READABLE);
    let output = host.run(Script::ReadState).await.unwrap();
    assert!(!output.stdout.contains("PRIVADA") && !output.stdout.contains("COMPARTILHADA"), "{}", output.stdout);
    let expected = State {
        rules: Some("*nat\n-A PREROUTING -j PXH-PRE\nCOMMIT\n".into()),
        sockets: "tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:*\n".into(),
        wireguard: Some(
            "wg0\t(none)\tPUBLICA\t51820\toff\nwg0\tPAR\t(none)\t192.0.2.9:4000\t10.9.0.2/32\t1700000000\t10\t20\t25\n"
                .into(),
        ),
        addresses: "2: ens3 inet 192.0.2.10/24 scope global ens3\n".into(),
        default_route: "default via 192.0.2.1 dev ens3\n".into(),
        neighbors: "192.0.2.41 dev ens3 lladdr bc:24:11:00:00:01 REACHABLE\n".into(),
        forwarding: true,
    };
    assert_eq!(State::parse(&output.stdout), Some(expected));
}

/// VPS recém-criada: a falta dos programas não é erro, e é diferente de "sem regras".
#[tokio::test]
async fn read_state_works_before_wireguard_and_iptables_exist() {
    let only: Vec<_> = READABLE.into_iter().filter(|(name, _)| !matches!(*name, "wg" | "iptables-save")).collect();
    let state = State::parse(&FakeHost::new(&only).run(Script::ReadState).await.unwrap().stdout).unwrap();
    assert_eq!((state.rules, state.wireguard), (None, None));
}

/// Uma leitura que falhou não pode parecer "nenhuma regra".
#[tokio::test]
async fn read_state_fails_when_a_program_fails() {
    for broken in ["iptables-save", "ss", "wg", "ip"] {
        let programs = READABLE.map(|(name, body)| (name, if name == broken { "exit 4" } else { body }));
        let result = FakeHost::new(&programs).run(Script::ReadState).await;
        assert!(matches!(result, Err(RunError::Failed(_))), "{broken}: {result:?}");
    }
}

#[tokio::test]
async fn parse_refuses_cut_output_and_ignores_lookalike_markers() {
    let mut programs = READABLE;
    programs[0].1 = "echo '#pxh:00 sockets'";
    let output = FakeHost::new(&programs).run(Script::ReadState).await.unwrap().stdout;
    assert_eq!(State::parse(&output).unwrap().rules.as_deref(), Some("#pxh:00 sockets\n"));
    let cut = output.trim_end().rsplit_once('\n').unwrap().0;
    assert_eq!(State::parse(cut), None);
    assert_eq!(State::parse(""), None);
}

const RESTORE: &str = "echo \"$*\" >> \"$root/calls\"; /bin/cat > \"$root/rules$#\"";

#[tokio::test]
async fn apply_chains_tests_everything_before_applying() {
    let host = FakeHost::new(&[("iptables-restore", RESTORE)]);
    let tricky = format!("{RULES}# $(touch \"$root/x\") `id` \\ ' \" EOF\nEOF\n");
    host.run(Script::ApplyChains(tricky.clone())).await.unwrap();
    assert_eq!(read(host.path("calls")), "-w 5 --noflush --test\n-w 5 --noflush\n");
    assert_eq!(read(host.path("rules4")), tricky);
    assert_eq!(read(host.path("rules3")), tricky);

    let refusing = "echo \"$*\" >> \"$root/calls\"; [ $# = 3 ]";
    let host = FakeHost::new(&[("iptables-restore", refusing)]);
    assert!(matches!(host.run(Script::ApplyChains(RULES.into())).await, Err(RunError::Failed(_))));
    assert_eq!(read(host.path("calls")), "-w 5 --noflush --test\n");
}

#[tokio::test]
async fn persist_replaces_the_file_only_after_reading_everything() {
    let host = FakeHost::new(&READABLE);
    let output = host.run(Script::Persist).await.unwrap();
    assert!(!persisted(&output));
    assert!(!host.path("iptables").exists());

    fs::create_dir(host.path("iptables")).unwrap();
    assert!(persisted(&host.run(Script::Persist).await.unwrap()));
    let saved = host.path("iptables/rules.v4");
    assert!(read(saved.clone()).contains("PXH-PRE"));
    assert_eq!(fs::metadata(&saved).unwrap().permissions().mode() & 0o777, 0o640);

    for broken in ["echo '*nat'; exit 4", "true"] {
        let host = FakeHost::new(&[("iptables-save", broken)]);
        fs::create_dir(host.path("iptables")).unwrap();
        fs::write(host.path("iptables/rules.v4"), "anterior").unwrap();
        assert!(matches!(host.run(Script::Persist).await, Err(RunError::Failed(_))));
        assert_eq!(read(host.path("iptables/rules.v4")), "anterior");
        assert_eq!(fs::read_dir(host.path("iptables")).unwrap().count(), 1);
    }
}

#[tokio::test]
async fn local_runner_is_shareable_and_respects_the_limit() {
    let host = FakeHost::new(&[("iptables-save", "exec sleep 30")]);
    fs::create_dir(host.path("iptables")).unwrap();
    let shared: Arc<dyn Runner> = Arc::new(Local { shell: host.local.shell.clone() });
    let result = tokio::spawn(async move { shared.run(&Script::Persist, Duration::from_millis(500)).await }).await;
    assert!(matches!(result.unwrap(), Err(RunError::Timeout)));
}

// ── WireGuard ────────────────────────────────────────────────────────────────────────────────

const CALLS: &str = "echo \"${0##*/} $*\" >> \"$root/calls\"";

fn wg0() -> network::Iface {
    "wg0".to_owned().try_into().unwrap()
}

fn calls(host: &FakeHost) -> String {
    fs::read_to_string(host.path("calls")).unwrap_or_default()
}

fn wireguard_host(link_up: bool) -> FakeHost {
    let ip = if link_up { CALLS } else { "echo \"ip $*\" >> \"$root/calls\"; exit 1" };
    FakeHost::new(&[
        ("ip", ip),
        ("wg", CALLS),
        ("wg-quick", "echo \"wg-quick $*\" >> \"$root/calls\"; echo '[Interface]'"),
        ("systemctl", CALLS),
        ("sysctl", CALLS),
        ("iptables", "echo \"iptables $*\" >> \"$root/calls\"; [ \"$3\" != -C ]"),
        ("apt-get", CALLS),
    ])
}

#[tokio::test]
async fn writing_wireguard_keeps_a_copy_and_applies_without_restarting() {
    let host = wireguard_host(true);
    fs::create_dir(host.path("wireguard")).unwrap();
    fs::write(host.path("wireguard/wg0.conf"), "anterior").unwrap();
    let text = "[Interface]\nPrivateKey = x\n# $(touch \"$root/x\") ' \" EOF\n";
    host.run(Script::WriteWireguard { iface: wg0(), text: Secret::new(text) }).await.unwrap();
    assert_eq!(read(host.path("wireguard/wg0.conf")), text);
    assert!(!host.path("x").exists());
    let copies: Vec<_> = fs::read_dir(host.path("wireguard")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(copies.len(), 2, "{copies:?}");
    let copy = copies.iter().find(|n| n.to_str().unwrap().starts_with("wg0.conf.pxh-")).unwrap();
    assert_eq!(read(host.path("wireguard").join(copy)), "anterior");
    assert_eq!(fs::metadata(host.path("wireguard/wg0.conf")).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(calls(&host).contains("wg syncconf wg0") && !calls(&host).contains("restart"), "{}", calls(&host));

    let down = wireguard_host(false);
    fs::create_dir(down.path("wireguard")).unwrap();
    fs::write(down.path("wireguard/wg0.conf"), "anterior").unwrap();
    down.run(Script::WriteWireguard { iface: wg0(), text: Secret::new(text) }).await.unwrap();
    assert!(!calls(&down).contains("syncconf"));

    let missing = wireguard_host(true);
    let result = missing.run(Script::WriteWireguard { iface: wg0(), text: Secret::new(text) }).await;
    assert!(matches!(result, Err(RunError::Failed(_))), "só altera uma configuração que existe");
}

#[tokio::test]
async fn installing_wireguard_opens_the_port_only_when_asked() {
    let host = wireguard_host(true);
    let port = PortNumber::new(51820);
    host.run(Script::InstallWireguard { iface: wg0(), text: Secret::new("[Interface]\n"), port }).await.unwrap();
    let done = calls(&host);
    assert!(
        done.contains("systemctl enable wg-quick@wg0.service")
            && done.contains("systemctl restart wg-quick@wg0.service")
    );
    assert!(done.contains("iptables -w 5 -I INPUT 1 -p udp --dport 51820 -j ACCEPT"), "{done}");
    assert!(!done.contains("apt-get"), "o wg-quick já existe");
    assert_eq!(read(host.path("sysctl/99-proxhaven.conf")), "net.ipv4.ip_forward=1\n");

    let host = wireguard_host(true);
    host.run(Script::InstallWireguard { iface: wg0(), text: Secret::new("[Interface]\n"), port: None }).await.unwrap();
    assert!(!calls(&host).contains("INPUT"));
}

#[tokio::test]
async fn removing_wireguard_keeps_the_configuration() {
    let host = wireguard_host(false);
    fs::create_dir(host.path("wireguard")).unwrap();
    fs::write(host.path("wireguard/wg0.conf"), "conf").unwrap();
    host.run(Script::RemoveWireguard(wg0())).await.unwrap();
    assert!(calls(&host).contains("systemctl disable --now wg-quick@wg0.service"));
    let kept: Vec<_> = fs::read_dir(host.path("wireguard")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(kept.len() == 1 && kept[0].to_str().unwrap().starts_with("wg0.conf.pxh-removed-"), "{kept:?}");
}

#[tokio::test]
async fn only_the_newest_copies_of_a_configuration_are_kept() {
    let host = wireguard_host(false);
    fs::create_dir(host.path("wireguard")).unwrap();
    let write = |name: &str| fs::write(host.path("wireguard").join(name), name).unwrap();
    let names = || {
        let mut all: Vec<_> = fs::read_dir(host.path("wireguard"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        all
    };
    write("wg0.conf");
    for day in 1..=7 {
        write(&format!("wg0.conf.pxh-2020010{day}000000"));
        write(&format!("wg0.conf.pxh-removed-2020010{day}000000"));
    }
    // De outra interface ou feitas por outra pessoa: nunca são apagadas.
    let others = ["wg0.conf.bak", "wg0.conf.pxh-2020", "wg1.conf.pxh-20200101000000"];
    others.iter().for_each(|name| write(name));

    host.run(Script::WriteWireguard { iface: wg0(), text: Secret::new("novo\n") }).await.unwrap();
    let left = names();
    let copies: Vec<_> = left.iter().filter(|n| n.starts_with("wg0.conf.pxh-2") && n.len() > 20).collect();
    assert_eq!(copies.len(), 5, "{left:?}");
    assert_eq!(copies[0], "wg0.conf.pxh-20200104000000", "saem as mais antigas");
    assert_eq!(read(host.path("wireguard").join(copies[4])), "wg0.conf", "a cópia de agora fica");
    assert_eq!(left.iter().filter(|n| n.contains("removed")).count(), 7);

    host.run(Script::RemoveWireguard(wg0())).await.unwrap();
    let left = names();
    assert_eq!(left.iter().filter(|n| n.contains("removed")).count(), 5, "{left:?}");
    assert!(others.iter().all(|name| left.iter().any(|n| n == name)), "{left:?}");
}

// ── Volta automática ─────────────────────────────────────────────────────────────────────────

/// `iptables` simulado: cada linha de `hooks` é "tabela cadeia alvo", na ordem; `chains` lista as cadeias criadas.
const IPTABLES: &str = r#"[ "$1" = -w ] && shift 2
table=filter; [ "$1" = -t ] && { table=$2; shift 2; }
f="$root/hooks"; touch "$f"
case "$1" in
  -n) grep -qx "$table $3" "$root/chains" ;;
  -C) grep -qx "$table $2 $4" "$f" ;;
  -I) { echo "$table $2 $5"; cat "$f"; } > "$f.new" && mv "$f.new" "$f" ;;
  -D) n=$(grep -nx "$table $2 $4" "$f" | head -1 | cut -d: -f1); [ -n "$n" ] && sed -i.bak "${n}d" "$f" ;;
  *) exit 2 ;;
esac"#;

fn firewall(hooks: &str, chains: &str) -> FakeHost {
    let host = FakeHost::new(&[
        ("iptables", IPTABLES),
        ("systemctl", "echo \"systemctl $*\" >> \"$root/calls\"; [ \"$2\" != --quiet ] || [ -e \"$root/armed\" ]"),
        ("systemd-run", "echo \"systemd-run $*\" >> \"$root/calls\"; touch \"$root/armed\""),
    ]);
    fs::write(host.path("hooks"), hooks).unwrap();
    fs::write(host.path("chains"), chains).unwrap();
    host
}

const OURS: &str = "filter FORWARD PXH-FWD\nnat PREROUTING PXH-PRE\nnat POSTROUTING PXH-POST\n";
const LEGACY_CHAINS: &str = "filter WGM-FWD\nnat WGM-PRE\nnat WGM-POST\n";

#[tokio::test]
async fn rollback_hands_traffic_back_before_leaving() {
    let host = firewall(&format!("{OURS}nat PREROUTING DOCKER\n"), LEGACY_CHAINS);
    host.run(Script::Rollback).await.unwrap();
    let hooks = read(host.path("hooks"));
    assert_eq!(
        hooks,
        "nat POSTROUTING WGM-POST\nnat PREROUTING WGM-PRE\nfilter FORWARD WGM-FWD\nnat PREROUTING DOCKER\n"
    );
    host.run(Script::Rollback).await.unwrap();
    assert_eq!(read(host.path("hooks")), hooks, "repetir não muda nada");

    let without_legacy = firewall(OURS, "");
    without_legacy.run(Script::Rollback).await.unwrap();
    assert_eq!(read(without_legacy.path("hooks")), "", "sem o WG Manager, só desliga as nossas");
}

#[tokio::test]
async fn arming_schedules_the_same_rollback_on_the_machine() {
    let host = firewall(OURS, LEGACY_CHAINS);
    host.run(Script::Arm { seconds: 1 }).await.unwrap();
    let done = calls(&host);
    assert!(done.contains("systemd-run --quiet --unit=proxhaven-rollback"), "{done}");
    assert!(!done.contains("--on-active"), "um serviço que espera, sem timer: {done}");
    let script = host.path("run/rollback.sh");
    assert!(read(script.clone()).contains("sleep 1\n"));
    assert_eq!(fs::metadata(host.path("run")).unwrap().permissions().mode() & 0o777, 0o700);
    assert!(disarmed(&host.run(Script::Disarm).await.unwrap()), "cancelada enquanto esperava");

    let run_scheduled = || {
        Command::new("/bin/bash")
            .arg(&script)
            .env("PATH", format!("{}:/usr/bin:/bin", host.path("bin").display()))
            .status()
            .unwrap()
    };
    assert!(run_scheduled().success());
    assert!(read(host.path("hooks")).starts_with("nat POSTROUTING WGM-POST"), "o agendado faz a mesma volta");
    assert!(!disarmed(&host.run(Script::Disarm).await.unwrap()), "a volta já tinha começado");

    // Sem o serviço esperando (a máquina reiniciou, por exemplo), nunca diz que cancelou.
    host.run(Script::Arm { seconds: 1 }).await.unwrap();
    fs::remove_file(host.path("armed")).unwrap();
    assert!(!disarmed(&host.run(Script::Disarm).await.unwrap()));
}

#[tokio::test]
async fn disarming_after_the_rollback_started_finishes_it() {
    let host = firewall(OURS, LEGACY_CHAINS);
    host.run(Script::Arm { seconds: 1 }).await.unwrap();
    // A volta começou e foi interrompida antes de religar os ganchos.
    fs::write(host.path("run/rollback.fired"), "").unwrap();
    assert!(!disarmed(&host.run(Script::Disarm).await.unwrap()));
    assert!(read(host.path("hooks")).starts_with("nat POSTROUTING WGM-POST"), "terminou a volta");
}

#[tokio::test]
async fn arming_fails_when_nothing_can_be_scheduled() {
    let no_timer = FakeHost::new(&[("systemctl", "exit 3"), ("systemd-run", "true")]);
    assert!(matches!(no_timer.run(Script::Arm { seconds: 120 }).await, Err(RunError::Failed(_))));
    let host = FakeHost::new(&[("systemctl", "true")]);
    let result = Local { shell: host.local.shell.clone() }.run(&Script::Arm { seconds: 120 }, LIMIT).await;
    // Sem systemd-run no PATH simulado, só se o sistema tiver um.
    if !std::path::Path::new("/usr/bin/systemd-run").exists() {
        assert!(matches!(result, Err(RunError::Failed(_))));
    }
}

// ── Demais ───────────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn legacy_service_is_stopped_and_disabled() {
    let host = FakeHost::new(&[("systemctl", "echo \"systemctl $*\" >> \"$root/calls\"; echo inactive")]);
    let output = host.run(Script::Legacy(LegacyAction::Stop)).await.unwrap();
    assert_eq!(output.stdout.trim().lines().last(), Some("inactive"));
    assert!(calls(&host).starts_with("systemctl disable --now wg-proxy-manager.service\n"));
    let host = FakeHost::new(&[("systemctl", "echo \"systemctl $*\" >> \"$root/calls\"; echo active")]);
    host.run(Script::Legacy(LegacyAction::Status)).await.unwrap();
    assert_eq!(calls(&host), "systemctl is-active wg-proxy-manager.service\n");
}

#[tokio::test]
async fn backup_lists_every_file() {
    let host = FakeHost::new(&[("iptables-save", "printf '*nat\\nCOMMIT\\n'")]);
    fs::create_dir(host.path("wireguard")).unwrap();
    fs::create_dir(host.path("iptables")).unwrap();
    fs::write(host.path("wireguard/wg0.conf"), "[Interface]\n").unwrap();
    fs::write(host.path("iptables/rules.v4"), "salvas\n").unwrap();
    let files = backup_files(&host.run(Script::Backup).await.unwrap().stdout).unwrap();
    let names: Vec<_> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["rules", "rules.v4", "wireguard/wg0.conf"]);
    assert_eq!(files[2].1, "[Interface]\n");
    assert_eq!(backup_files("#pxh:1\n#pxh:1 rules\n*nat\n"), None, "saída cortada");
}

#[tokio::test]
async fn tasks_have_safe_identifiers() {
    let id = TaskId::random().unwrap();
    assert_eq!(TaskId::parse(id.as_str()), Some(id.clone()));
    for bad in ["", "../../etc", "0000000-0000-0000-0000-000000000000", "AAAAAAAA-0000-0000-0000-000000000000x"] {
        assert_eq!(TaskId::parse(bad), None, "{bad}");
    }
    let host = FakeHost::new(&[("systemctl", CALLS)]);
    host.run(Script::StartTask(id.clone())).await.unwrap();
    assert_eq!(calls(&host), format!("systemctl start --no-block proxhaven-guest-task@{}.service\n", id.as_str()));
}
