use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::str::FromStr;

use serde::Deserialize;
use url::Url;

/// Conteúdo de `/etc/proxhaven/config.toml`. Todas as opções têm um padrão.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub listen: SocketAddr,
    /// Endereço público, quando houver um proxy na frente. Usado para conferir a origem.
    pub origin: Option<Url>,
    /// Certificado próprio. Sem ele, o painel gera um em `data_dir`.
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
    pub pve_url: Url,
    pub helper_socket: PathBuf,
    pub data_dir: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from((Ipv4Addr::LOCALHOST, 8787)),
            origin: None,
            tls_cert: None,
            tls_key: None,
            pve_url: Url::parse("https://127.0.0.1:8006").expect("endereço fixo"),
            helper_socket: "/run/proxhaven/helper.sock".into(),
            data_dir: "/var/lib/proxhaven".into(),
        }
    }
}

impl FromStr for Config {
    type Err = toml::de::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        toml::from_str(text)
    }
}
