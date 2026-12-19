//! Mudança da rede do próprio servidor, que volta sozinha se não for confirmada.
//!
//! As cópias ficam no disco antes de qualquer mudança. A volta é feita por um serviço à parte do
//! systemd, que continua valendo se este aqui cair; se o servidor reiniciar, quem volta é a unidade
//! `proxhaven-network-restore`, antes de a rede subir.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use protocol::tools::{HostInterface, HostNet, HostNetOp, ToolCode, V4, V6};
use rustix::fs::{FlockOperation, flock};
use serde::{Deserialize, Serialize};

use crate::interfaces::{Declared, EditError, edit, edit_hosts, parse, revision};
use crate::run::run;
use crate::{Config, Refusal, usage};

const QUICK: Duration = Duration::from_secs(10);
/// Um servidor DHCP que não responde segura o comando por um bom tempo.
const RELOAD: Duration = Duration::from_secs(75);

/// Mudança em teste.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pending {
    id: String,
    name: String,
    undo_at: i64,
}

struct Files<'a>(&'a Config);

impl Files<'_> {
    fn dir(&self) -> PathBuf {
        self.0.state_dir.join("network")
    }

    fn note(&self) -> PathBuf {
        self.dir().join("pending.json")
    }

    /// Originais e as cópias deles.
    fn pairs(&self) -> [(&Path, PathBuf); 2] {
        [(&self.0.interfaces, self.dir().join("interfaces")), (&self.0.hosts, self.dir().join("hosts"))]
    }

    /// Só um por vez mexe nos arquivos: o serviço ou a volta automática.
    fn lock(&self, wait: bool) -> Result<File, Refusal> {
        fs::create_dir_all(self.dir()).map_err(failed)?;
        fs::set_permissions(self.dir(), Permissions::from_mode(0o700)).map_err(failed)?;
        let path = self.dir().join("lock");
        let file =
            OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(path).map_err(failed)?;
        let how = if wait { FlockOperation::LockExclusive } else { FlockOperation::NonBlockingLockExclusive };
        flock(&file, how).map_err(|_| ToolCode::NetPending)?;
        Ok(file)
    }

    fn pending(&self) -> Option<Pending> {
        serde_json::from_slice(&fs::read(self.note()).ok()?).ok()
    }

    fn back_up(&self, pending: &Pending) -> io::Result<()> {
        for (original, copy) in self.pairs() {
            replace(&copy, &fs::read(original)?)?;
        }
        replace(&self.note(), &serde_json::to_vec(pending)?)
    }

    fn restore(&self) -> io::Result<()> {
        for (original, copy) in self.pairs() {
            replace(original, &fs::read(copy)?)?;
        }
        self.forget()
    }

    fn forget(&self) -> io::Result<()> {
        match fs::remove_file(self.note()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

fn failed(error: io::Error) -> Refusal {
    tracing::error!(%error, "falha nos arquivos da rede");
    Refusal::with(ToolCode::NetFailed, error.to_string())
}

/// Troca o arquivo de uma vez, mantendo as permissões. Uma queda de energia deixa o antigo ou o novo inteiro.
fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let mode = fs::metadata(path).map_or(0o600, |m| m.permissions().mode() & 0o7777);
    let mut name = path.as_os_str().to_owned();
    name.push(".proxhaven");
    let mut file = OpenOptions::new().create(true).truncate(true).write(true).open(&name)?;
    file.set_permissions(Permissions::from_mode(mode))?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(&name, path)?;
    File::open(path.parent().unwrap_or(path))?.sync_all()
}

fn random_id() -> io::Result<String> {
    let mut bytes = [0; 8];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn unit(id: &str) -> String {
    format!("proxhaven-network-undo-{id}.service")
}

pub async fn handle(config: &Config, op: HostNetOp) -> Result<HostNet, Refusal> {
    match op {
        HostNetOp::Show => {}
        HostNetOp::Apply { revision, name, enabled, v4, v6 } => {
            apply(config, &revision, &name, enabled, &v4, &v6).await?;
        }
        HostNetOp::Confirm => {
            let files = Files(config);
            let _lock = files.lock(false)?;
            let pending = files.pending().ok_or(ToolCode::NetExpired)?;
            files.forget().map_err(failed)?;
            // Sem a anotação, a volta que ainda espera já não faz nada. Parar é só arrumação.
            let _ = run(config, "systemctl", &["stop", &unit(&pending.id)], QUICK).await;
        }
        HostNetOp::Undo => {
            let files = Files(config);
            let _lock = files.lock(false)?;
            let pending = files.pending().ok_or(ToolCode::NetExpired)?;
            files.restore().map_err(failed)?;
            reload(config).await?;
            let _ = run(config, "systemctl", &["stop", &unit(&pending.id)], QUICK).await;
        }
    }
    show(config).await
}

async fn show(config: &Config) -> Result<HostNet, Refusal> {
    let text = fs::read_to_string(&config.interfaces).map_err(failed)?;
    let (addresses, route) = tokio::try_join!(
        run(config, "ip", &["-j", "-s", "address", "show"], QUICK),
        run(config, "ip", &["-j", "route", "show", "default"], QUICK),
    )?;
    let (live, main) = (usage::interfaces(&addresses.stdout), usage::main_interface(&route.stdout));
    let row = |d: Declared| {
        let now = live.iter().find(|l| l.name == d.name);
        HostInterface {
            main: main.as_ref() == Some(&d.name),
            up: now.is_some_and(|n| n.up),
            addresses: now.map(|n| n.addresses.clone()).unwrap_or_default(),
            kind: d.kind.into(),
            name: d.name,
            ports: d.ports,
            enabled: d.enabled,
            v4: d.v4,
            v6: d.v6,
        }
    };
    let pending = Files(config).pending();
    Ok(HostNet {
        revision: revision(&text),
        interfaces: parse(&text).into_iter().map(row).collect(),
        undo_at: pending.as_ref().map(|p| p.undo_at),
        trying: pending.map(|p| p.name),
        pending_elsewhere: config.pending_elsewhere(),
    })
}

fn fixed_v4(v4: &V4) -> Option<IpAddr> {
    match v4 {
        V4::Static { address, .. } => Some(address.addr().into()),
        _ => None,
    }
}

fn fixed_v6(v6: &V6) -> Option<IpAddr> {
    match v6 {
        V6::Static { address, .. } => Some(address.addr().into()),
        _ => None,
    }
}

async fn apply(config: &Config, seen: &str, name: &str, on: bool, v4: &V4, v6: &V6) -> Result<(), Refusal> {
    let files = Files(config);
    let _lock = files.lock(false)?;
    if files.pending().is_some() || config.pending_elsewhere() {
        return Err(ToolCode::NetPending.into());
    }
    let text = fs::read_to_string(&config.interfaces).map_err(failed)?;
    if revision(&text) != seen {
        return Err(ToolCode::NetChanged.into());
    }
    let new = edit(&text, name, on, v4, v6).map_err(|e| Refusal::with(ToolCode::NetInvalid, e.reason()))?;
    // O que foi escrito tem de ser lido de volta igual ao pedido.
    let before = parse(&text).into_iter().find(|d| d.name == name).ok_or(ToolCode::NetUnsupported)?;
    let after = parse(&new).into_iter().find(|d| d.name == name).ok_or(ToolCode::NetUnsupported)?;
    if (&after.v4, &after.v6, after.enabled) != (&Some(v4.clone()), &Some(v6.clone()), on) {
        return Err(ToolCode::NetUnsupported.into());
    }
    if new == text {
        return Ok(());
    }
    // Desligar a ponte a apaga, e as máquinas ligadas nela ficariam sem rede até reiniciar.
    let turned_off = before.enabled && !on;
    if turned_off && before.kind == "bridge" {
        let ports = run(config, "ip", &["-j", "link", "show", "master", name], QUICK).await?;
        if !ports.ok() || usage::has_guests(&ports.stdout) {
            return Err(Refusal::with(ToolCode::NetInvalid, EditError::InUse.reason()));
        }
    }
    let mut hosts = fs::read_to_string(&config.hosts).map_err(failed)?;
    let moves =
        [(before.v4.as_ref().and_then(fixed_v4), fixed_v4(v4)), (before.v6.as_ref().and_then(fixed_v6), fixed_v6(v6))];
    for (old, new) in moves {
        if let (Some(old), Some(new)) = (old, new)
            && old != new
        {
            hosts = edit_hosts(&hosts, old, new);
        }
    }

    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let id = random_id().map_err(failed)?;
    let pending = Pending { id, name: name.to_owned(), undo_at: now + i64::from(config.undo_after) };
    files.back_up(&pending).map_err(failed)?;
    let change = async {
        arm(config, &pending).await?;
        if turned_off {
            // Aplicar o arquivo não desliga uma interface que só deixou de ser automática.
            system(config, &["ifdown", name]).await?;
        }
        replace(&config.interfaces, new.as_bytes()).map_err(failed)?;
        replace(&config.hosts, hosts.as_bytes()).map_err(failed)?;
        reload(config).await
    };
    if let Err(refusal) = change.await {
        tracing::warn!(name, ?refusal, "a mudança de rede falhou e foi desfeita");
        files.restore().map_err(failed)?;
        let _ = reload(config).await;
        let _ = run(config, "systemctl", &["stop", &unit(&pending.id)], QUICK).await;
        return Err(refusal);
    }
    Ok(())
}

/// Deixa a volta marcada antes de mudar qualquer coisa.
async fn arm(config: &Config, pending: &Pending) -> Result<(), Refusal> {
    let unit = format!("--unit={}", unit(&pending.id));
    let program = config.program.to_string_lossy();
    let seconds = config.undo_after.to_string();
    let args = ["--quiet", "--collect", &unit, &program, "undo", &pending.id, &seconds];
    let armed = run(config, "systemd-run", &args, QUICK).await?;
    if armed.ok() { Ok(()) } else { Err(Refusal::with(ToolCode::NetFailed, armed.last_line())) }
}

async fn reload(config: &Config) -> Result<(), Refusal> {
    system(config, &["ifreload", "-a"]).await
}

/// Roda numa unidade própria, para o cliente DHCP que o comando inicia não morrer junto com este serviço.
async fn system(config: &Config, command: &[&str]) -> Result<(), Refusal> {
    let mut args = vec!["--quiet", "--collect", "--wait", "--pipe", "--property=KillMode=process"];
    args.extend(command);
    let output = run(config, "systemd-run", &args, RELOAD).await?;
    if output.ok() { Ok(()) } else { Err(Refusal::with(ToolCode::NetFailed, output.last_line())) }
}

/// Volta automática, no processo à parte. Não faz nada se a mudança já foi confirmada ou desfeita.
pub async fn undo(config: &Config, id: &str) -> Result<bool, Refusal> {
    let files = Files(config);
    let _lock = files.lock(true)?;
    if files.pending().is_none_or(|p| p.id != id) {
        return Ok(false);
    }
    files.restore().map_err(failed)?;
    reload(config).await?;
    Ok(true)
}

/// Na partida do servidor, antes de a rede subir: uma mudança não confirmada não sobrevive.
pub fn restore_at_boot(config: &Config) -> Result<bool, Refusal> {
    let files = Files(config);
    let _lock = files.lock(true)?;
    if files.pending().is_none() {
        return Ok(false);
    }
    files.restore().map_err(failed)?;
    Ok(true)
}
