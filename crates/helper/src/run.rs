//! Executa scripts fixos no servidor e nas VPS.
//!
//! O texto de cada script está aqui. O que varia entra por variável ou por heredoc com marcador
//! aleatório, sempre no stdin: nada aparece nos argumentos do processo.

use std::fmt::Write as _;
use std::fs::{DirBuilder, Permissions};
use std::future::Future;
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::time::Duration;

use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_STANDARD_NO_PAD};
use network::{Hostname, PortNumber, User};
use pve_client::Secret;
use tempfile::TempDir;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::timeout;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// `-1` se o processo nem começou ou foi morto por um sinal.
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("sem resposta")]
    Unreachable,
    #[error("a identidade SSH mudou")]
    HostKeyChanged,
    /// Identidade apresentada, como `tipo base64`. Nada foi executado.
    #[error("a identidade SSH ainda não foi confirmada")]
    HostKeyUnknown { key: String },
    #[error("acesso negado")]
    Denied,
    /// O script pode ter sido executado em parte.
    #[error("tempo esgotado")]
    Timeout,
    #[error("o script terminou com o código {}", .0.code)]
    Failed(Output),
}

/// Scripts fixos, escolhidos por variante.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Script {
    /// Só leitura. A saída é lida com [`State::parse`].
    ReadState,
    /// Entrada pronta de `iptables-restore --noflush`. Não cria os ganchos em `PREROUTING` e afins.
    ApplyChains(String),
    /// Grava as regras atuais para valerem depois de reiniciar. Veja [`persisted`].
    Persist,
}

impl Script {
    /// Texto enviado ao `bash`. É `Secret` porque outras variantes podem levar chaves.
    fn text(&self) -> io::Result<Secret> {
        let (values, body) = match self {
            Self::ReadState => (format!("mark='#pxh:{}'\n", nonce()?), READ_STATE),
            Self::ApplyChains(rules) => (value("rules", rules)?, APPLY_CHAINS),
            Self::Persist => (String::new(), PERSIST),
        };
        // Dentro de uma função, um script que chegue cortado não executa nada.
        Ok(Secret::new(format!(
            "main() {{\nset -euo pipefail\numask 077\nexport LC_ALL=C PATH=\"$PATH:/usr/local/sbin:/usr/sbin:/sbin\"\n\
             {values}{body}}}\nmain </dev/null\n"
        )))
    }
}

const READ_STATE: &str = r##"
section() { printf '%s %s\n' "$mark" "$1"; }
printf '%s\n' "$mark"
if command -v iptables-save >/dev/null; then
  section rules
  iptables-save
fi
section sockets
ss -Htulnp
if command -v wg >/dev/null; then
  section wireguard
  # Chave privada (linha de interface) e chave pré-compartilhada (linha de participante) ficam na máquina.
  wg show all dump | awk -F '\t' -v OFS='\t' 'NF == 5 { $2 = "(none)"; print } NF == 9 { $3 = "(none)"; print }'
fi
section addresses
ip -4 -o addr
section default_route
ip -4 route show default
section forwarding
cat /proc/sys/net/ipv4/ip_forward
section end
"##;

/// O teste prévio evita aplicar uma tabela e falhar na seguinte.
const APPLY_CHAINS: &str = r#"
printf '%s' "$rules" | iptables-restore -w 5 --noflush --test
printf '%s' "$rules" | iptables-restore -w 5 --noflush
"#;

const PERSIST: &str = r#"
dir=/etc/iptables
if [ ! -d "$dir" ]; then
  echo absent
  return 0
fi
new="$dir/.rules.v4.pxh"
trap 'rm -f "$new"' EXIT
iptables-save > "$new"
[ -s "$new" ]
chmod 640 "$new"
sync
mv -f "$new" "$dir/rules.v4"
echo saved
"#;

/// Se [`Script::Persist`] gravou o arquivo. `false` quando a máquina não tem `/etc/iptables`.
pub fn persisted(output: &Output) -> bool {
    output.stdout.trim() == "saved"
}

fn nonce() -> io::Result<String> {
    let mut bytes = [0; 16];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| io::Error::other("sem números aleatórios"))?;
    Ok(bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

/// Define uma variável do script com um texto qualquer, que o `bash` nunca interpreta.
fn value(name: &str, text: &str) -> io::Result<String> {
    let end = format!("PXH_{}", nonce()?);
    let newline = if text.ends_with('\n') { "" } else { "\n" };
    // `read` devolve 1 ao chegar ao fim do texto.
    Ok(format!("IFS= read -r -d '' {name} <<'{end}' || true\n{text}{newline}{end}\n"))
}

/// Resultado de [`Script::ReadState`], ainda como texto de cada programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// `iptables-save`. `None` se o programa não existe.
    pub rules: Option<String>,
    /// `ss -Htulnp`
    pub sockets: String,
    /// `wg show all dump`, com `(none)` no lugar dos segredos. `None` se o programa não existe.
    pub wireguard: Option<String>,
    /// `ip -4 -o addr`
    pub addresses: String,
    /// `ip -4 route show default`
    pub default_route: String,
    pub forwarding: bool,
}

impl State {
    /// `None` se a saída estiver incompleta.
    pub fn parse(stdout: &str) -> Option<Self> {
        let (mark, rest) = stdout.split_once('\n')?;
        if !mark.starts_with("#pxh:") {
            return None;
        }
        let mut sections: Vec<(&str, String)> = Vec::new();
        for line in rest.split_inclusive('\n') {
            match line.strip_prefix(mark) {
                Some(name) => sections.push((name.trim(), String::new())),
                None => sections.last_mut()?.1.push_str(line),
            }
        }
        let mut take = |name: &str| {
            let index = sections.iter().position(|(n, _)| *n == name)?;
            Some(sections.swap_remove(index).1)
        };
        take("end")?;
        Some(Self {
            rules: take("rules"),
            sockets: take("sockets")?,
            wireguard: take("wireguard"),
            addresses: take("addresses")?,
            default_route: take("default_route")?,
            forwarding: take("forwarding")?.trim() == "1",
        })
    }
}

pub type Run<'a> = Pin<Box<dyn Future<Output = Result<Output, RunError>> + Send + 'a>>;

/// Onde um script roda. `Ok` só com código de saída zero.
pub trait Runner: Send + Sync {
    fn run<'a>(&'a self, script: &'a Script, limit: Duration) -> Run<'a>;
}

/// O próprio servidor.
#[derive(Debug, Clone)]
pub struct Local {
    /// Caminho do `bash`.
    pub shell: PathBuf,
}

impl Runner for Local {
    fn run<'a>(&'a self, script: &'a Script, limit: Duration) -> Run<'a> {
        let mut shell = Command::new(&self.shell);
        shell.arg("-s");
        Box::pin(async move {
            let output = async { execute(shell, &script.text()?).await };
            match timeout(limit, output).await {
                Ok(Ok(output)) if output.code == 0 => Ok(output),
                Ok(Ok(output)) => Err(RunError::Failed(output)),
                Ok(Err(error)) => Err(not_started(&error)),
                Err(_) => Err(RunError::Timeout),
            }
        })
    }
}

/// Uma VPS, pelo cliente `ssh` do sistema.
#[derive(Debug, Clone)]
pub struct Ssh {
    pub program: PathBuf,
    pub host: Hostname,
    pub port: PortNumber,
    pub user: User,
    pub key: Secret,
    /// Identidade confirmada, como `tipo base64`.
    pub host_key: Option<String>,
    /// Pasta em memória. Guarda a chave só durante a execução.
    pub runtime_dir: PathBuf,
}

impl Runner for Ssh {
    fn run<'a>(&'a self, script: &'a Script, limit: Duration) -> Run<'a> {
        Box::pin(async move {
            // Ao sair, também por tempo esgotado ou cancelamento, a pasta é apagada.
            let dir = self.work_dir().map_err(|e| not_started(&e))?;
            let session = async {
                match self.host_key.as_deref().filter(|key| key_bytes(key).is_some()) {
                    Some(key) => self.execute(script, key, dir.path()).await,
                    None => self.introduce(dir.path()).await,
                }
            };
            timeout(limit, session).await.unwrap_or(Err(RunError::Timeout))
        })
    }
}

/// Nome usado no `known_hosts` temporário, para não depender de endereço e porta.
const ALIAS: &str = "proxhaven";

impl Ssh {
    fn work_dir(&self) -> io::Result<TempDir> {
        DirBuilder::new().recursive(true).mode(0o700).create(&self.runtime_dir)?;
        tempfile::Builder::new().prefix("ssh-").permissions(Permissions::from_mode(0o700)).tempdir_in(&self.runtime_dir)
    }

    fn command(&self, known_hosts: &Path) -> Command {
        let mut ssh = Command::new(&self.program);
        ssh.env("LC_ALL", "C").env_remove("SSH_AUTH_SOCK").args(["-F", "/dev/null", "-T"]);
        for option in [
            "BatchMode=yes",
            "IdentitiesOnly=yes",
            "IdentityAgent=none",
            "GlobalKnownHostsFile=/dev/null",
            "UpdateHostKeys=no",
            "ConnectTimeout=10",
            "ServerAliveInterval=5",
            "ServerAliveCountMax=3",
        ] {
            ssh.args(["-o", option]);
        }
        ssh.arg("-o").arg(format!("HostKeyAlias={ALIAS}"));
        ssh.arg("-o").arg(format!("UserKnownHostsFile={}", known_hosts.display()));
        ssh.args(["-p", &self.port.to_string(), "-l", self.user.as_str()]);
        ssh
    }

    async fn execute(&self, script: &Script, host_key: &str, dir: &Path) -> Result<Output, RunError> {
        let (key, known_hosts) = (dir.join("key"), dir.join("known_hosts"));
        let prepared = write_private(&key, &[self.key.expose().trim_end(), "\n"])
            .and_then(|()| write_private(&known_hosts, &[ALIAS, " ", host_key, "\n"]))
            .and_then(|()| script.text());
        let text = prepared.map_err(|e| not_started(&e))?;
        let mut ssh = self.command(&known_hosts);
        ssh.args(["-o", "StrictHostKeyChecking=yes", "-i"]).arg(key).args(["--", self.host.as_str()]);
        // Uma VPS só com root pode nem ter o `sudo`.
        ssh.arg(if self.user.as_str() == "root" { "/bin/bash -s" } else { "sudo -n /bin/bash -s" });
        let output = execute(ssh, &text).await.map_err(|e| not_started(&e))?;
        match output.code {
            0 => Ok(output),
            // O `ssh` usa 255 para as próprias falhas.
            255 => Err(connection_error(&output.stderr)),
            _ if sudo_refused(&output.stderr) => Err(RunError::Denied),
            _ => Err(RunError::Failed(output)),
        }
    }

    /// Conecta só para ler a identidade: sem a chave do usuário e sem script.
    async fn introduce(&self, dir: &Path) -> Result<Output, RunError> {
        let known_hosts = dir.join("known_hosts");
        write_private(&known_hosts, &[]).map_err(|e| not_started(&e))?;
        let mut ssh = self.command(&known_hosts);
        ssh.args(["-o", "StrictHostKeyChecking=accept-new", "-o", "PreferredAuthentications=none"]);
        ssh.args(["--", self.host.as_str(), "exit"]);
        execute(ssh, &Secret::new("")).await.map_err(|e| not_started(&e))?;
        let seen = std::fs::read_to_string(&known_hosts).unwrap_or_default();
        let key = seen.lines().find_map(|line| line.strip_prefix(ALIAS)).map(str::trim);
        match key.filter(|key| key_bytes(key).is_some()) {
            Some(key) => Err(RunError::HostKeyUnknown { key: key.to_owned() }),
            None => Err(RunError::Unreachable),
        }
    }
}

/// O `sudo` também avisa de problemas que não impedem a execução, como nome da máquina sem endereço.
fn sudo_refused(stderr: &str) -> bool {
    let refusals = ["sudo: a password is required", "is not in the sudoers file", "is not allowed to execute"];
    refusals.iter().any(|text| stderr.contains(text))
}

fn connection_error(stderr: &str) -> RunError {
    if stderr.contains("HOST IDENTIFICATION HAS CHANGED") || stderr.contains("Host key verification failed") {
        RunError::HostKeyChanged
    } else if stderr.contains("Permission denied") {
        RunError::Denied
    } else {
        RunError::Unreachable
    }
}

/// Conteúdo de uma identidade `tipo base64`. Recusa qualquer outra coisa, inclusive outra linha.
fn key_bytes(key: &str) -> Option<Vec<u8>> {
    let (kind, data) = key.split_once(' ')?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "-.@".contains(c);
    (!kind.is_empty() && !data.is_empty() && kind.chars().all(plain)).then(|| BASE64_STANDARD.decode(data).ok())?
}

/// Impressão de uma identidade `tipo base64`, como o `ssh-keygen -l` mostra.
pub fn fingerprint(key: &str) -> Option<String> {
    let hash = digest(&SHA256, &key_bytes(key)?);
    Some(format!("SHA256:{}", BASE64_STANDARD_NO_PAD.encode(hash)))
}

fn write_private(path: &Path, parts: &[&str]) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    parts.iter().try_for_each(|part| file.write_all(part.as_bytes()))
}

fn not_started(error: &io::Error) -> RunError {
    RunError::Failed(Output { code: -1, stdout: String::new(), stderr: error.to_string() })
}

async fn execute(mut command: Command, input: &Secret) -> io::Result<Output> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = command.spawn()?;
    let stdin = child.stdin.take();
    let write = async {
        if let Some(mut stdin) = stdin {
            // Quem termina sem ler tudo fecha o stdin; o código de saída explica o motivo.
            let _ = stdin.write_all(input.expose().as_bytes()).await;
        }
    };
    let ((), output) = tokio::join!(write, child.wait_with_output());
    let output = output?;
    Ok(Output {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}
