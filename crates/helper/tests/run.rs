use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use helper::run::{Local, Output, RunError, Runner, Script, Ssh, State, fingerprint, persisted};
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
            "#!/bin/bash\nPATH='{root}/bin':/usr/bin:/bin\nsed 's#/etc/iptables#{root}/iptables#g' | /bin/bash \"$@\"\n"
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
