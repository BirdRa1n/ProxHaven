//! Mensagens trocadas entre `proxhaven-web` e `proxhaven-tools`.
//!
//! Cada conexão leva um quadro com o pedido e, depois dele, o conteúdo enviado, até o fim da escrita.
//! A resposta tem a mesma forma.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::time::Duration;
use std::{fmt, io};

use files::{Disk, FileCode, FileOp, FileReply};
use ipnet::{Ipv4Net, Ipv6Net};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;

use crate::{MAX_RESPONSE, TicketWire, read_frame, write_frame};

/// A aplicação da rede e o `docker` de um container lento cabem com folga.
const CALL_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    Host,
    Guest(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolsRequest {
    pub auth: TicketWire,
    pub op: ToolOp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolOp {
    Files {
        place: Place,
        op: FileOp,
    },
    Docker {
        vmid: u32,
        op: DockerOp,
    },
    Usage {
        place: Place,
    },
    HostNet {
        op: HostNetOp,
    },
    /// Versões novas e o andamento de uma atualização.
    Updates,
    /// Instala a versão mais nova, que precisa ser esta.
    Update {
        version: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToolReply {
    Files(FileReply),
    Docker(DockerReply),
    Usage(Usage),
    HostNet(HostNet),
    Updates(Updates),
    Refused { code: ToolCode, detail: Option<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolCode {
    Forbidden,
    /// Só `root@pam`.
    RootOnly,
    BadRequest,
    /// O container está desligado ou fica em outro servidor.
    GuestStopped,
    Privileged,
    File(FileCode),
    DockerMissing,
    DockerFailed,
    /// Já há um download de imagem em andamento neste container.
    DockerBusy,
    NetInvalid,
    /// O arquivo mudou desde que a página foi aberta.
    NetChanged,
    /// Há mudança esperando confirmação, aqui ou no painel oficial.
    NetPending,
    /// A mudança já tinha voltado quando a confirmação chegou.
    NetExpired,
    NetUnsupported,
    NetFailed,
    /// O GitHub não respondeu, ou respondeu algo inesperado.
    UpdateOffline,
    UpdateBusy,
    /// A versão pedida não é mais a mais nova, ou já está instalada.
    UpdateChanged,
    Internal,
}

impl ToolCode {
    pub fn api_code(self) -> &'static str {
        match self {
            Self::Forbidden => "pve.forbidden",
            Self::RootOnly => "tools.root_only",
            Self::BadRequest => "request.invalid",
            Self::GuestStopped => "tools.guest_stopped",
            Self::Privileged => "tools.privileged",
            Self::File(code) => match code {
                FileCode::InvalidPath => "files.invalid_path",
                FileCode::NotFound => "files.not_found",
                FileCode::Denied => "files.denied",
                FileCode::Exists => "files.exists",
                FileCode::NotFolder => "files.not_folder",
                FileCode::IsFolder => "files.is_folder",
                FileCode::TooLarge => "files.too_large",
                FileCode::Binary => "files.binary",
                FileCode::Changed => "files.changed",
                FileCode::OtherDisk => "files.other_disk",
                FileCode::NoSpace => "files.no_space",
                FileCode::ReadOnly => "files.read_only",
                FileCode::Special => "files.special",
                FileCode::Failed => "files.failed",
            },
            Self::DockerMissing => "docker.missing",
            Self::DockerFailed => "docker.failed",
            Self::DockerBusy => "docker.busy",
            Self::NetInvalid => "hostnet.invalid",
            Self::NetChanged => "hostnet.changed",
            Self::NetPending => "hostnet.pending",
            Self::NetExpired => "hostnet.expired",
            Self::NetUnsupported => "hostnet.unsupported",
            Self::NetFailed => "hostnet.failed",
            Self::UpdateOffline => "update.offline",
            Self::UpdateBusy => "update.busy",
            Self::UpdateChanged => "update.changed",
            Self::Internal => "internal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum DockerOp {
    Show,
    /// Processador, memória e rede de cada container. Leva uns dois segundos.
    Stats,
    Logs {
        id: String,
    },
    Start {
        id: String,
    },
    Stop {
        id: String,
    },
    Restart {
        id: String,
    },
    /// Baixa a versão atual da imagem, em segundo plano.
    Pull {
        image: String,
    },
    /// Como anda o último download.
    Progress,
    RemoveImage {
        id: String,
    },
    /// Apaga as imagens que nenhum container usa.
    Prune,
}

impl DockerOp {
    pub fn is_read(&self) -> bool {
        matches!(self, Self::Show | Self::Stats | Self::Logs { .. } | Self::Progress)
    }

    pub fn describe(&self) -> (&'static str, &str) {
        match self {
            Self::Show => ("show", ""),
            Self::Stats => ("stats", ""),
            Self::Logs { id } => ("logs", id),
            Self::Start { id } => ("start", id),
            Self::Stop { id } => ("stop", id),
            Self::Restart { id } => ("restart", id),
            Self::Pull { image } => ("pull", image),
            Self::Progress => ("progress", ""),
            Self::RemoveImage { id } => ("remove_image", id),
            Self::Prune => ("prune", ""),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DockerReply {
    Overview {
        version: String,
        containers: Vec<DockerContainer>,
        images: Vec<DockerImage>,
        disk: Vec<DockerDisk>,
    },
    Stats {
        containers: Vec<DockerStats>,
    },
    Logs {
        text: String,
    },
    Progress {
        pull: Option<Pull>,
    },
    /// Espaço liberado, como o Docker escreve.
    Pruned {
        freed: String,
    },
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockerContainer {
    pub id: String,
    pub name: String,
    pub image: String,
    /// `running`, `exited`, `paused`…
    pub state: String,
    /// Texto do Docker, como `Up 11 hours (healthy)`.
    pub status: String,
    pub health: Option<String>,
    pub ports: String,
    pub networks: String,
    pub project: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockerImage {
    pub id: String,
    /// `None` numa imagem sem nome, que sobrou de uma atualização.
    pub name: Option<String>,
    pub size: String,
    pub created: String,
    /// Containers que a usam, ligados ou não.
    pub used_by: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DockerDisk {
    /// `Images`, `Containers`, `Local Volumes` ou `Build Cache`.
    pub kind: String,
    pub size: String,
    pub reclaimable: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockerStats {
    pub id: String,
    /// Porcentagem de um núcleo: passa de 100 com vários.
    pub cpu: f64,
    pub memory: String,
    pub memory_percent: f64,
    pub network: String,
    pub disk: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    pub image: String,
    pub running: bool,
    pub ok: Option<bool>,
    pub last: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Updates {
    /// Versão instalada.
    pub current: String,
    /// Versões mais novas que a instalada, da mais nova para a mais antiga.
    pub releases: Vec<Release>,
    /// Versão sendo instalada agora.
    pub installing: Option<String>,
    /// Última tentativa, se ela falhou.
    pub failed: Option<UpdateFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    /// Notas da versão, em Markdown, como publicadas no GitHub.
    pub notes: String,
    /// Data de publicação, em ISO 8601.
    pub published: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateFailure {
    pub version: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub disks: Vec<Disk>,
    pub interfaces: Vec<Interface>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interface {
    pub name: String,
    pub up: bool,
    pub mac: Option<String>,
    pub addresses: Vec<String>,
    pub received: u64,
    pub sent: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum V4 {
    Off,
    Dhcp,
    Static { address: Ipv4Net, gateway: Option<Ipv4Addr> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum V6 {
    Off,
    /// Anunciado pelo roteador.
    Auto,
    Dhcp,
    Static {
        address: Ipv6Net,
        gateway: Option<Ipv6Addr>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum HostNetOp {
    Show,
    /// Aplica e volta sozinho se não for confirmado.
    Apply {
        revision: String,
        name: String,
        enabled: bool,
        v4: V4,
        v6: V6,
    },
    Confirm,
    Undo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostNet {
    /// Muda quando o arquivo de configuração muda.
    pub revision: String,
    pub interfaces: Vec<HostInterface>,
    /// Segundos desde 1970 em que a mudança em teste volta sozinha.
    pub undo_at: Option<i64>,
    /// Interface da mudança em teste.
    pub trying: Option<String>,
    /// Há mudança pendente no painel oficial.
    pub pending_elsewhere: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInterface {
    pub name: String,
    /// `bridge`, `bond`, `vlan` ou `physical`.
    pub kind: String,
    /// Interfaces ligadas a esta ponte ou agregação.
    pub ports: Vec<String>,
    pub enabled: bool,
    /// `None` quando a configuração usa algo que o painel não edita.
    pub v4: Option<V4>,
    pub v6: Option<V6>,
    pub up: bool,
    pub addresses: Vec<String>,
    /// É por ela que o servidor sai para a internet.
    pub main: bool,
}

#[derive(Debug, Clone)]
pub struct ToolsClient {
    path: PathBuf,
}

impl fmt::Display for ToolsClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.path.display().fmt(f)
    }
}

impl ToolsClient {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// O conteúdo da resposta, quando houver, continua na conexão devolvida.
    pub async fn call(&self, request: &ToolsRequest, body: &[u8]) -> io::Result<(ToolReply, UnixStream)> {
        let call = async {
            let mut stream = UnixStream::connect(&self.path).await?;
            write_frame(&mut stream, request).await?;
            // Uma recusa pode chegar antes de todo o conteúdo ser lido: a resposta é que vale.
            let _ = stream.write_all(body).await;
            let _ = stream.shutdown().await;
            let reply = serde_json::from_slice(&read_frame(&mut stream, MAX_RESPONSE).await?)?;
            Ok((reply, stream))
        };
        tokio::time::timeout(CALL_TIMEOUT, call).await?
    }
}
