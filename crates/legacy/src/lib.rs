//! Leitura do banco do WG Manager e relatório de migração.
//!
//! Nada aqui altera o banco original. [`read`] não carrega segredos: chaves e tokens viram "presente"
//! ou "ausente" já na consulta. Só [`read_secrets`] e [`read_ssh_key`] os leem, para assumir a
//! configuração.

mod nat;
mod reader;
mod report;
mod secrets;

use serde::{Deserialize, Serialize};

pub use nat::parse_nat;
pub use reader::{read, snapshot};
pub use report::{Count, Entity, Issue, KnownGuest, MigrationReport, report};
pub use secrets::{
    CredentialSetup, GuestSetup, KeyError, LegacySetup, Mode, RuleSetup, RuleSource, Secret, TunnelSetup, VpsSetup,
    read_secrets, read_ssh_key,
};

#[derive(Debug, thiserror::Error)]
pub enum LegacyError {
    #[error("banco do WG Manager não encontrado")]
    NotFound,
    #[error("sem acesso ao banco do WG Manager: {0}")]
    Io(#[from] std::io::Error),
    #[error("versão do banco do WG Manager não reconhecida")]
    UnsupportedSchema,
    #[error("falha ao ler o banco do WG Manager: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Proto {
    Tcp,
    Udp,
}

/// Dados lidos do WG Manager. Nunca contém segredos, só se eles existem.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LegacyData {
    pub vps: Vec<LegacyVps>,
    pub guests: Vec<LegacyGuest>,
    pub rules: Vec<LegacyRule>,
    pub tunnels: Vec<LegacyTunnel>,
    pub routes: Vec<LegacyRoute>,
    pub credentials: Vec<LegacyCredential>,
    pub sites: Vec<LegacySite>,
    /// Regras de DNAT ativas no host, lidas à parte.
    pub host_rules: Vec<HostRule>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyVps {
    pub id: i64,
    pub name: String,
    pub has_key: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyGuest {
    pub id: i64,
    pub vmid: u32,
    pub name: Option<String>,
    /// Endereço na VPN, sem a máscara.
    pub wg_ip: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyRule {
    pub id: i64,
    pub vps_id: Option<i64>,
    pub guest_id: Option<i64>,
    pub vmid: Option<u32>,
    pub port: u16,
    pub protocols: Vec<Proto>,
    pub target_ip: Option<String>,
    pub target_port: Option<u16>,
    pub description: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyTunnel {
    pub id: i64,
    pub guest_id: Option<i64>,
    pub name: String,
    pub has_token: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyRoute {
    pub id: i64,
    pub tunnel_id: i64,
    pub public_url: String,
    pub service: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyCredential {
    pub id: i64,
    pub name: String,
    pub has_token: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacySite {
    pub id: i64,
    pub hostname: String,
    pub upstream_ip: String,
    pub upstream_port: u16,
    pub vmid: Option<u32>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostRule {
    pub port: u16,
    /// Igual a `port`, exceto em regras de faixa.
    pub port_end: u16,
    pub protocol: Proto,
    pub target: String,
    /// Criada pelo WG Manager, na cadeia própria dele.
    pub managed: bool,
}
