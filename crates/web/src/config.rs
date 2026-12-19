use std::net::{IpAddr, Ipv4Addr, SocketAddr};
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
    pub tools_socket: PathBuf,
    pub data_dir: PathBuf,
    /// De onde chegam as conexões do proxy que fica na frente do painel, como o túnel da Cloudflare.
    pub trusted_proxies: Vec<IpAddr>,
    /// Cabeçalho em que esse proxy informa o endereço do visitante, como `cf-connecting-ip`.
    pub client_ip_header: Option<String>,
    /// Consulta as versões publicadas no GitHub quando alguém abre o painel.
    pub check_updates: bool,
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
            tools_socket: "/run/proxhaven-tools/tools.sock".into(),
            data_dir: "/var/lib/proxhaven".into(),
            trusted_proxies: Vec::new(),
            client_ip_header: None,
            check_updates: true,
        }
    }
}

impl FromStr for Config {
    type Err = toml::de::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        toml::from_str(text)
    }
}
