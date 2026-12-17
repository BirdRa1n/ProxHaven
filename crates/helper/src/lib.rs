//! Serviço root do ProxHaven, com operações fechadas.

mod ops;
pub mod run;
mod server;
pub mod store;
pub mod vault;

use std::path::PathBuf;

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
    pub legacy_db: PathBuf,
    /// Programa e argumentos que listam as regras de NAT.
    pub nat_command: Vec<String>,
    /// Pasta privada para a cópia temporária do banco.
    pub work_dir: PathBuf,
}
