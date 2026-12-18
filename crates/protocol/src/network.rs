//! Pedidos e respostas da área de rede. É também o contrato da API web: `GET /api/network` devolve
//! [`NetworkView`], e `POST /api/network` recebe [`NetworkRequest`] e devolve [`NetReply`].
//!
//! Datas são segundos desde 1970 (UTC).

use std::fmt;
use std::net::Ipv4Addr;

use network::{Hostname, Iface, Name, Path, PortNumber, Protocol, User, WgKey};
use serde::{Deserialize, Serialize};

/// Segredo em trânsito. Aparece no JSON, nunca em `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretText(pub String);

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkRequest {
    /// Revisão em que a mudança se baseia. Obrigatória em tudo que altera; ignorada em leituras.
    pub revision: Option<u64>,
    pub op: NetOp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum NetOp {
    Show,

    // Portas
    SaveForward {
        forward: ForwardInput,
    },
    RemoveForward {
        id: i64,
    },
    /// Aplica o cadastro de novo na VPS indicada, ou em todas, e no servidor.
    Reapply {
        vps: Option<i64>,
    },

    // VPS e WireGuard
    AddVps {
        name: Name,
        host: Hostname,
        port: PortNumber,
        user: User,
        key: SecretText,
    },
    /// Confirma a identidade SSH mostrada em `VpsView::seen_host_key`.
    TrustHostKey {
        id: i64,
        key: String,
    },
    DetectVps {
        id: i64,
    },
    InstallWireguard {
        id: i64,
    },
    ConnectHost {
        id: i64,
    },
    /// `forwards` deve ser a lista exata das regras ativas que deixarão de funcionar.
    RemoveVps {
        id: i64,
        forwards: Vec<i64>,
    },
    AddDevice {
        vps: i64,
        name: Name,
    },
    RemovePeer {
        vps: i64,
        key: WgKey,
    },
    RotateKeys {
        id: i64,
    },

    // Containers
    RunGuestTask {
        vmid: u32,
        task: GuestTask,
    },
    ShowTask {
        id: String,
    },

    // Cloudflare
    AddAccount {
        name: Name,
        account: String,
        token: SecretText,
    },
    RemoveAccount {
        id: i64,
    },
    CreateTunnel {
        account: i64,
        name: Name,
        vmid: Option<u32>,
    },
    AdoptTunnel {
        account: i64,
        tunnel: String,
        place: TunnelPlace,
    },
    RemoveTunnel {
        id: i64,
    },
    SaveRoute {
        route: RouteInput,
    },
    RemoveRoute {
        tunnel: i64,
        host: Hostname,
    },

    // Troca do WG Manager
    Inspect,
    Decide {
        finding: String,
        choice: Choice,
    },
    BackUp,
    StopLegacy,
    Take {
        place: Place,
    },
    Keep {
        place: Place,
    },
    GiveBack {
        place: Place,
    },
    UndoTakeover,
    RemoveLeftovers {
        findings: Vec<String>,
    },
    CleanUp,
}

impl NetOp {
    /// Só mostra; não exige a revisão nem altera nada.
    pub fn is_read(&self) -> bool {
        matches!(self, Self::Show | Self::ShowTask { .. })
    }

    /// Quanto o painel espera a resposta. Uma alteração soma os prazos de vários comandos em mais de
    /// uma máquina, e ainda pode esperar a anterior terminar.
    pub fn time_limit(&self) -> std::time::Duration {
        std::time::Duration::from_secs(if self.is_read() { 30 } else { 900 })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum NetReply {
    View {
        view: Box<NetworkView>,
    },
    /// Única vez em que a configuração do aparelho aparece.
    Device {
        text: SecretText,
        view: Box<NetworkView>,
    },
    Task {
        task: TaskView,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetworkView {
    pub revision: u64,
    /// `false` enquanto o WG Manager for o dono da rede.
    pub editable: bool,
    pub vps: Vec<VpsView>,
    pub forwards: Vec<ForwardView>,
    pub accounts: Vec<AccountView>,
    pub tunnels: Vec<TunnelView>,
    pub issues: Vec<NetIssue>,
    pub takeover: TakeoverView,
}

// ── Portas ───────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardInput {
    /// `None` cria; com valor, altera.
    pub id: Option<i64>,
    pub vps: i64,
    pub port: PortNumber,
    pub protocol: Protocol,
    pub target: Target,
    pub target_port: PortNumber,
    /// `None` deixa o ProxHaven escolher.
    pub path: Option<Path>,
    pub description: Option<Name>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Guest { vmid: u32 },
    Address { ip: Ipv4Addr },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForwardView {
    pub id: i64,
    pub vps: i64,
    pub port: PortNumber,
    pub protocol: Protocol,
    pub target: Target,
    pub target_port: PortNumber,
    pub path: Path,
    /// Escolhido pelo usuário, e não automático.
    pub path_fixed: bool,
    pub description: Option<String>,
    pub enabled: bool,
    /// Endereço usado agora pela regra.
    pub address: Ipv4Addr,
    pub on_vps: Seen,
    /// `None` quando o caminho não passa pelo servidor.
    pub on_host: Option<Seen>,
    pub reach: Reach,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seen {
    Active,
    Partial,
    Missing,
    Disabled,
    NoAnswer,
}

/// Teste de conexão pelo endereço público.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    Open,
    Closed,
    /// UDP não responde a um teste simples.
    NotTestable,
    Untested,
}

// ── VPS e WireGuard ──────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VpsView {
    pub id: i64,
    pub name: String,
    pub host: Hostname,
    pub port: PortNumber,
    pub user: User,
    pub state: VpsState,
    /// Impressão da identidade SSH apresentada e ainda não confirmada, como o `ssh-keygen -l` mostra.
    pub seen_host_key: Option<String>,
    pub address: Option<String>,
    /// Endereço do servidor Proxmox neste túnel.
    pub gateway: Option<Ipv4Addr>,
    pub public: Option<Iface>,
    pub checked_at: Option<i64>,
    pub peers: Vec<PeerView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VpsState {
    /// Falta confirmar a identidade SSH.
    Untrusted,
    /// Responde, mas ainda não tem WireGuard.
    NoWireguard,
    /// Tem WireGuard, mas sem o servidor Proxmox.
    NotConnected,
    Ready,
    NoAnswer,
    HostKeyChanged,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeerView {
    pub key: WgKey,
    pub name: Option<String>,
    pub address: String,
    pub role: PeerRole,
    pub last_seen: Option<i64>,
    pub rx: u64,
    pub tx: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PeerRole {
    Host,
    Guest { vmid: u32 },
    Device,
    Unknown,
}

// ── Containers ───────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "task", rename_all = "snake_case", deny_unknown_fields)]
pub enum GuestTask {
    InstallWireguard {
        vps: i64,
    },
    RemoveWireguard,
    /// `replace` confirma a troca de um `cloudflared` que já usa outro túnel.
    InstallCloudflared {
        tunnel: i64,
        replace: bool,
    },
    RemoveCloudflared,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskView {
    pub id: String,
    pub vmid: u32,
    pub state: TaskState,
    pub log: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Running,
    Done,
    Failed,
}

// ── Cloudflare ───────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountView {
    pub id: i64,
    pub name: String,
    /// Permissões que faltam ao token. `None` se ainda não foi conferido.
    pub missing: Option<Vec<Grant>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grant {
    Tunnels,
    Dns,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TunnelView {
    /// `None` em túneis encontrados no Cloudflare e ainda não adotados.
    pub id: Option<i64>,
    pub account: i64,
    pub tunnel: String,
    pub name: String,
    pub place: TunnelPlace,
    pub state: TunnelState,
    pub routes: Vec<RouteView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TunnelPlace {
    Guest { vmid: u32 },
    Host,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelState {
    Healthy,
    Degraded,
    Down,
    Inactive,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteInput {
    pub tunnel: i64,
    pub host: Hostname,
    pub service: Service,
    /// Confirma a troca de um registro DNS que aponta para outro lugar.
    pub replace_dns: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub scheme: Scheme,
    pub host: Hostname,
    pub port: PortNumber,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scheme {
    Http,
    Https,
    Tcp,
    Ssh,
    Rdp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteView {
    pub host: String,
    /// Como está no Cloudflare; pode ser um tipo que o painel não edita.
    pub service: String,
    /// `None` quando o painel não sabe editar este serviço.
    pub editable: Option<Service>,
    /// Criada fora do painel.
    pub outside: bool,
    pub dns: DnsState,
    /// Outra entrada do mesmo endereço vem antes, e esta nunca é usada.
    pub shadowed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DnsState {
    Ok,
    Missing,
    Elsewhere { to: String },
    Unknown,
}

// ── Avisos ───────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum NetIssue {
    RuleMissing {
        forward: i64,
    },
    VpsSilent {
        vps: i64,
    },
    TunnelDown {
        tunnel: i64,
    },
    /// O endereço da máquina agora é usado por outra.
    AddressTaken {
        forward: i64,
        vmid: Option<u32>,
    },
    AddressOutsideLan {
        forward: i64,
    },
    /// WG Manager religado depois da troca.
    LegacyRunning,
}

// ── Troca do WG Manager ──────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakeoverView {
    pub stage: Stage,
    pub findings: Vec<Finding>,
    /// Na ordem em que devem ser assumidos: as VPS e, por fim, o servidor.
    pub places: Vec<PlaceView>,
    /// Mudanças que deixariam de valer ao voltar para o WG Manager.
    pub changes_since: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum Stage {
    /// WG Manager não instalado: não há o que trocar.
    NotNeeded,
    Idle,
    Inspected,
    BackedUp,
    Stopped,
    Done {
        undo_until: i64,
    },
    Undone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Place {
    Vps { id: i64 },
    Host,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceView {
    pub place: Place,
    pub name: String,
    pub state: PlaceState,
    pub checks: Vec<PortCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PlaceState {
    Legacy,
    /// Assumido, mas volta sozinho em `until` sem confirmação.
    Trying {
        until: i64,
    },
    Taken,
    RolledBack {
        reason: RollbackReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RollbackReason {
    Expired,
    Asked,
    CheckFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortCheck {
    pub forward: i64,
    pub before: Reach,
    pub after: Reach,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub what: FindingKind,
    /// Onde foi encontrada.
    pub place: Option<Place>,
    /// Linha exata do `iptables`, quando houver.
    pub line: Option<String>,
    pub choices: Vec<Choice>,
    /// `None` enquanto ninguém decidiu, nos casos em que o painel não pode decidir sozinho.
    pub choice: Option<Choice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum FindingKind {
    DisabledButActive {
        port: u16,
        protocol: Protocol,
    },
    NotRegistered {
        port: u16,
        protocol: Protocol,
        target: String,
    },
    DifferentTarget {
        port: u16,
        protocol: Protocol,
        registered: String,
        active: String,
    },
    /// Regra antiga coberta por outra da mesma porta.
    HiddenOldRule {
        port: u16,
        protocol: Protocol,
        target: String,
    },
    NeverConnectedPeer {
        address: String,
    },
    UnknownTunnel {
        tunnel: String,
    },
    TunnelWithoutGuest {
        name: String,
    },
    RouteWithoutTunnel {
        host: String,
    },
    UnknownTarget {
        port: u16,
        target: String,
    },
    /// Exige a escolha `Accept` antes de continuar.
    SitesNotSupported {
        count: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Leave,
    Import,
    RemoveLater,
    Accept,
}

/// Motivo de uma recusa. Na API web vira `network.<código>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetErrorCode {
    Stale,
    LegacyActive,
    NotFound,
    InvalidTarget,
    PortInUse,
    NoGateway,
    Unreachable,
    Denied,
    HostKeyUnknown,
    HostKeyChanged,
    AddressUnknown,
    GuestUnsupported,
    GuestStopped,
    OtherTunnel,
    Busy,
    CloudflareDenied,
    CloudflareUnreachable,
    CloudflareFailed,
    DnsElsewhere,
    TunnelInUse,
    ConfirmationMismatch,
    TakeoverOrder,
    RollbackUnavailable,
    Expired,
    Failed,
}

impl NetErrorCode {
    /// Código da API web.
    pub fn api_code(self) -> &'static str {
        match self {
            Self::Stale => "network.stale",
            Self::LegacyActive => "network.legacy_active",
            Self::NotFound => "network.not_found",
            Self::InvalidTarget => "network.invalid_target",
            Self::PortInUse => "network.port_in_use",
            Self::NoGateway => "network.no_gateway",
            Self::Unreachable => "network.unreachable",
            Self::Denied => "network.denied",
            Self::HostKeyUnknown => "network.host_key_unknown",
            Self::HostKeyChanged => "network.host_key_changed",
            Self::AddressUnknown => "network.address_unknown",
            Self::GuestUnsupported => "network.guest_unsupported",
            Self::GuestStopped => "network.guest_stopped",
            Self::OtherTunnel => "network.other_tunnel",
            Self::Busy => "network.busy",
            Self::CloudflareDenied => "network.cloudflare_denied",
            Self::CloudflareUnreachable => "network.cloudflare_unreachable",
            Self::CloudflareFailed => "network.cloudflare_failed",
            Self::DnsElsewhere => "network.dns_elsewhere",
            Self::TunnelInUse => "network.tunnel_in_use",
            Self::ConfirmationMismatch => "network.confirmation_mismatch",
            Self::TakeoverOrder => "network.takeover_order",
            Self::RollbackUnavailable => "network.rollback_unavailable",
            Self::Expired => "network.expired",
            Self::Failed => "network.failed",
        }
    }
}
