//! Serviço root do ProxHaven para arquivos, Docker e rede do servidor.
//!
//! Fica separado do `proxhaven-helper` porque precisa entrar em containers e mexer no disco inteiro,
//! o que a proteção do outro serviço não permite.

mod access;
pub mod docker;
pub mod hostnet;
pub mod interfaces;
mod run;
mod server;
pub mod usage;

use std::path::{Path, PathBuf};

use url::Url;

pub use server::{bind, serve};

/// Configuração definida pela unidade do systemd. Nada daqui pode ser mudado por um pedido.
#[derive(Debug, Clone)]
pub struct Config {
    pub socket: PathBuf,
    /// Único usuário do sistema que pode conversar com o serviço.
    pub allowed_uid: u32,
    pub pve_url: Url,
    /// Candidatos a certificado do Proxmox; vale o primeiro que existir.
    pub certificates: Vec<PathBuf>,
    /// Onde estão os programas do sistema.
    pub path: String,
    /// O próprio programa, chamado de novo para cada operação de arquivos e para a volta da rede.
    pub program: PathBuf,
    pub interfaces: PathBuf,
    pub hosts: PathBuf,
    /// Cópias de segurança da rede enquanto uma mudança espera confirmação.
    pub state_dir: PathBuf,
    /// Segundos para confirmar uma mudança de rede.
    pub undo_after: u32,
}

impl Config {
    /// Valores de uma instalação comum.
    pub fn installed(socket: PathBuf, allowed_uid: u32, pve_url: Url, program: PathBuf) -> Self {
        Self {
            socket,
            allowed_uid,
            pve_url,
            certificates: ["/etc/pve/local/pveproxy-ssl.pem", "/etc/pve/local/pve-ssl.pem"].map(PathBuf::from).into(),
            path: "/usr/sbin:/usr/bin:/sbin:/bin".into(),
            program,
            interfaces: "/etc/network/interfaces".into(),
            hosts: "/etc/hosts".into(),
            state_dir: "/var/lib/proxhaven-tools".into(),
            undo_after: 120,
        }
    }

    /// Onde o painel oficial guarda mudanças ainda não aplicadas.
    fn pending_elsewhere(&self) -> bool {
        let mut name = self.interfaces.as_os_str().to_owned();
        name.push(".new");
        Path::new(&name).exists()
    }
}

/// Recusa, com o detalhe que a interface mostra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: protocol::tools::ToolCode,
    pub detail: Option<String>,
}

impl Refusal {
    pub fn with(code: protocol::tools::ToolCode, detail: impl Into<String>) -> Self {
        Self { code, detail: Some(detail.into()) }
    }
}

impl From<protocol::tools::ToolCode> for Refusal {
    fn from(code: protocol::tools::ToolCode) -> Self {
        Self { code, detail: None }
    }
}
