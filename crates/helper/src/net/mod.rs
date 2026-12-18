//! Área de rede: cadastro, máquinas e a troca do WG Manager.
//!
//! As alterações passam uma de cada vez. Cada uma confere a revisão, age nas máquinas e só então grava.

mod cloudflare;
mod follow;
mod guests;
mod import;
mod machines;
mod ports;
mod refresh;
mod takeover;
mod view;
mod vps;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub use machines::{Access, Machines, Probe, System};
use network::Snapshot;
use protocol::network::{NetErrorCode, NetIssue, NetOp, NetReply, NetworkRequest, NetworkView};

use crate::run::{Output, RunError, Runner, Script, State};
use crate::store::{SecretOf, Store, StoreError, Stored, Vps};
use crate::vault::Vault;

const READ_LIMIT: Duration = Duration::from_secs(30);
const APPLY_LIMIT: Duration = Duration::from_secs(60);
/// Idade a partir da qual uma tela pedida dispara nova leitura das máquinas.
const FRESH_FOR: Duration = Duration::from_secs(25);

/// Recusa com o código da API e um detalhe curto, sem segredos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: NetErrorCode,
    pub detail: Option<String>,
}

impl Refusal {
    pub fn new(code: NetErrorCode) -> Self {
        Self { code, detail: None }
    }

    pub fn with(code: NetErrorCode, detail: impl Into<String>) -> Self {
        Self { code, detail: Some(detail.into()) }
    }
}

impl From<StoreError> for Refusal {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Stale => Self::new(NetErrorCode::Stale),
            StoreError::NotFound => Self::new(NetErrorCode::NotFound),
            error => {
                tracing::error!(%error, "falha no banco de rede");
                Self::new(NetErrorCode::Failed)
            }
        }
    }
}

impl From<RunError> for Refusal {
    fn from(error: RunError) -> Self {
        match error {
            RunError::Unreachable | RunError::Timeout => Self::new(NetErrorCode::Unreachable),
            RunError::HostKeyChanged => Self::new(NetErrorCode::HostKeyChanged),
            RunError::HostKeyUnknown { .. } => Self::new(NetErrorCode::HostKeyUnknown),
            RunError::Denied => Self::new(NetErrorCode::Denied),
            // O texto do comando pode mostrar caminhos e nomes da máquina: fica só no registro.
            RunError::Failed(output) => {
                tracing::error!(code = output.code, line = ?last_line(&output), "um comando falhou na máquina");
                Self::with(NetErrorCode::Failed, "command")
            }
        }
    }
}

/// Última linha de erro, curta. Os scripts nunca escrevem segredos na saída de erro.
fn last_line(output: &Output) -> String {
    let line = output.stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    line.chars().take(200).collect()
}

pub type Outcome<T> = Result<T, Refusal>;

/// O que só vale enquanto o serviço roda.
#[derive(Default)]
struct Live {
    refreshed_at: Option<Instant>,
    refreshing: bool,
    /// Avisos sobre portas que seguem o endereço de uma máquina, por id da porta.
    follow: HashMap<i64, NetIssue>,
    /// Endereço novo visto uma vez, à espera da segunda leitura.
    pending: HashMap<i64, std::net::Ipv4Addr>,
    legacy_running: bool,
}

pub struct Net {
    store: Store,
    machines: Arc<dyn Machines>,
    queue: tokio::sync::Mutex<()>,
    legacy_db: PathBuf,
    state_dir: PathBuf,
    run_dir: PathBuf,
    cf_base: url::Url,
    live: Mutex<Live>,
    handshake_wait: Duration,
}

impl Net {
    /// `state_dir` guarda a chave mestra e o banco.
    pub fn open(state_dir: &Path, legacy_db: PathBuf, machines: Arc<dyn Machines>) -> Result<Arc<Self>, StoreError> {
        let data = state_dir.join("network");
        let vault = Vault::open(&state_dir.join("network.key"), &data)?;
        let store = Store::open(&data, vault)?;
        Ok(Arc::new(Self {
            store,
            machines,
            queue: tokio::sync::Mutex::new(()),
            legacy_db,
            state_dir: state_dir.to_owned(),
            run_dir: state_dir.join("run"),
            cf_base: cloudflare_url::official_url(),
            live: Mutex::default(),
            handshake_wait: Duration::from_secs(30),
        }))
    }

    /// Quanto esperar o contato da nova chave ao trocar as chaves. Os testes encurtam.
    pub fn with_handshake_wait(self: Arc<Self>, wait: Duration) -> Arc<Self> {
        let mut net = Arc::try_unwrap(self).unwrap_or_else(|_| panic!("ainda em uso"));
        net.handshake_wait = wait;
        Arc::new(net)
    }

    /// Pasta das tarefas dos containers e da volta automática.
    pub fn with_run_dir(self: Arc<Self>, dir: PathBuf) -> Arc<Self> {
        // O systemd aplica o modo de RuntimeDirectory a cada início; aqui ela fica só do root.
        {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            let made = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
            let closed = made.and_then(|()| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)));
            if let Err(error) = closed {
                tracing::error!(%error, "não foi possível fechar a pasta de execução");
            }
        }
        let mut net = Arc::try_unwrap(self).unwrap_or_else(|_| panic!("ainda em uso"));
        net.run_dir = dir;
        Arc::new(net)
    }

    /// Endereço da API do Cloudflare. Os testes usam um simulado.
    pub fn with_cloudflare(self: Arc<Self>, base: url::Url) -> Arc<Self> {
        let mut net = Arc::try_unwrap(self).unwrap_or_else(|_| panic!("ainda em uso"));
        net.cf_base = base;
        Arc::new(net)
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    fn live(&self) -> std::sync::MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub async fn handle(self: &Arc<Self>, user: &str, request: NetworkRequest) -> Outcome<NetReply> {
        match request.op {
            NetOp::Show => {
                self.expire()?;
                self.refresh_soon();
                return self.reply();
            }
            NetOp::ShowTask { id } => return Ok(NetReply::Task { task: self.show_task(&id)? }),
            _ => {}
        }
        let _turn = self.queue.lock().await;
        let expected = request.revision.ok_or(Refusal::new(NetErrorCode::Stale))?;
        if self.store.revision()? != expected {
            return Err(Refusal::new(NetErrorCode::Stale));
        }
        let action = format!("network.{}", op_name(&request.op));
        let entry = self.store.audit(user, &action, &self.describe(&request.op), "").ok();
        let result = self.change(expected, request.op).await;
        if let Some(entry) = entry {
            let outcome = match &result {
                Ok(_) => "ok",
                Err(refusal) => refusal.code.api_code(),
            };
            self.store.finish_audit(entry, outcome);
        }
        result
    }

    async fn change(&self, expected: u64, op: NetOp) -> Outcome<NetReply> {
        match op {
            NetOp::SaveForward { forward } => self.save_forward(expected, forward).await?,
            NetOp::RemoveForward { id } => self.remove_forward(expected, id).await?,
            NetOp::Reapply { vps } => self.reapply(vps).await?,
            NetOp::AddVps { name, host, port, user, key } => {
                self.add_vps(expected, name, host, port, user, key).await?
            }
            NetOp::TrustHostKey { id, key } => self.trust_host_key(expected, id, key).await?,
            NetOp::DetectVps { id } => self.detect_vps(expected, id).await?,
            NetOp::InstallWireguard { id } => self.install_wireguard(expected, id).await?,
            NetOp::ConnectHost { id } => self.connect_host(expected, id).await?,
            NetOp::RemoveVps { id, forwards } => self.remove_vps(expected, id, forwards).await?,
            NetOp::AddDevice { vps, name } => {
                let text = self.add_device(expected, vps, name).await?;
                let view = Box::new(self.view()?);
                return Ok(NetReply::Device { text: protocol::network::SecretText(text.expose().to_owned()), view });
            }
            NetOp::RemovePeer { vps, key } => self.remove_peer(expected, vps, key).await?,
            NetOp::RotateKeys { id } => self.rotate_keys(expected, id).await?,
            NetOp::RunGuestTask { vmid, task } => {
                return Ok(NetReply::Task { task: self.run_guest_task(expected, vmid, task).await? });
            }
            NetOp::AddAccount { name, account, token } => self.add_account(expected, name, account, token).await?,
            NetOp::RemoveAccount { id } => self.remove_account(expected, id)?,
            NetOp::CreateTunnel { account, name, vmid } => self.create_tunnel(expected, account, name, vmid).await?,
            NetOp::AdoptTunnel { account, tunnel, place } => {
                self.adopt_tunnel(expected, account, tunnel, place).await?
            }
            NetOp::RemoveTunnel { id } => self.remove_tunnel(expected, id).await?,
            NetOp::SaveRoute { route } => self.save_route(expected, route).await?,
            NetOp::RemoveRoute { tunnel, host } => self.remove_route(expected, tunnel, host).await?,
            NetOp::Inspect => self.inspect(expected).await?,
            NetOp::Decide { finding, choice } => self.decide(expected, &finding, choice)?,
            NetOp::BackUp => self.back_up(expected).await?,
            NetOp::StopLegacy => self.stop_legacy(expected).await?,
            NetOp::Take { place } => self.take(expected, place).await?,
            NetOp::Keep { place } => self.keep(expected, place).await?,
            NetOp::GiveBack { place } => self.give_back(expected, place).await?,
            NetOp::UndoTakeover => self.undo_takeover(expected).await?,
            NetOp::RemoveLeftovers { findings } => self.remove_leftovers(expected, findings).await?,
            NetOp::CleanUp => self.clean_up(expected).await?,
            NetOp::Show | NetOp::ShowTask { .. } => {}
        }
        self.reply()
    }

    fn reply(&self) -> Outcome<NetReply> {
        Ok(NetReply::View { view: Box::new(self.view()?) })
    }

    pub fn view(&self) -> Outcome<NetworkView> {
        let live = self.live();
        let legacy = self.legacy_db.exists();
        Ok(self.store.read(|v| view::build(v, &live, legacy))?)
    }

    /// Lê as máquinas em segundo plano, se a última leitura for antiga.
    fn refresh_soon(self: &Arc<Self>) {
        {
            let mut live = self.live();
            if live.refreshing || live.refreshed_at.is_some_and(|at| at.elapsed() < FRESH_FOR) {
                return;
            }
            live.refreshing = true;
        }
        let net = self.clone();
        tokio::spawn(async move {
            net.refresh_now().await;
        });
    }

    /// Lê todas as máquinas agora e guarda o que viu.
    ///
    /// Não entra na fila: só grava o que viu, sem mudar a revisão, e uma VPS lenta não pode
    /// atrasar uma confirmação da troca até o prazo dela acabar.
    pub async fn refresh_now(&self) {
        self.refresh().await;
        let mut live = self.live();
        live.refreshing = false;
        live.refreshed_at = Some(Instant::now());
    }

    fn work_dir(&self) -> &Path {
        &self.state_dir
    }

    fn backup_dir(&self) -> PathBuf {
        self.state_dir.join("backups")
    }

    fn editable(&self) -> Outcome<()> {
        if self.view()?.editable { Ok(()) } else { Err(Refusal::new(NetErrorCode::LegacyActive)) }
    }

    fn vps_runner(&self, vps: &Stored<Vps>) -> Outcome<Arc<dyn Runner>> {
        let key = self.store.read(|v| v.secret(SecretOf::SshKey(vps.id)))?.ok_or(Refusal::new(NetErrorCode::Denied))?;
        let c = &vps.config;
        let access =
            Access { host: c.host.clone(), port: c.port, user: c.user.clone(), key, host_key: c.host_key.clone() };
        Ok(self.machines.vps(access))
    }

    async fn read_state(runner: &dyn Runner) -> Outcome<State> {
        let output = runner.run(&Script::ReadState, READ_LIMIT).await?;
        State::parse(&output.stdout).ok_or(Refusal::with(NetErrorCode::Failed, "unreadable_state"))
    }

    /// Texto curto para a auditoria, sem segredos.
    fn describe(&self, op: &NetOp) -> String {
        match op {
            NetOp::SaveForward { forward } => {
                let id = forward.id.map_or_else(|| "+".to_owned(), |id| format!("#{id}"));
                format!("{id} {}/{:?}", forward.port, forward.protocol).to_lowercase()
            }
            NetOp::RemoveForward { id } => format!("#{id}"),
            _ => String::new(),
        }
    }
}

/// Nome da operação como no contrato, por exemplo `save_forward`.
fn op_name(op: &NetOp) -> String {
    serde_json::to_value(op).ok().and_then(|v| v.get("op")?.as_str().map(Into::into)).unwrap_or_default()
}

mod cloudflare_url {
    pub fn official_url() -> url::Url {
        url::Url::parse(::cloudflare::OFFICIAL_URL).unwrap_or_else(|_| unreachable!())
    }
}

/// Lê as cadeias de quem manda na máquina agora: as nossas, ou as do WG Manager antes da troca.
fn snapshot_of_owner(rules: &str) -> Snapshot {
    let raw = Snapshot::parse(rules);
    match raw.owner() {
        Some(owner) => Snapshot::parse_as(rules, owner),
        None if raw.has_legacy() => Snapshot::parse_as(rules, network::Owner::Legacy),
        None => raw,
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
