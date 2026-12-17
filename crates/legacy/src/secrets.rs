//! Leitura completa do WG Manager, com segredos, para assumir a configuração. Só o auxiliar usa.

use std::fmt;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};

use rusqlite::Row;
use zeroize::Zeroizing;

use crate::reader::{open_checked, protocols, routes, rows};
use crate::{LegacyError, LegacyRoute, Proto};

/// Mesmo limite do WG Manager ao cadastrar a chave.
const MAX_KEY_BYTES: usize = 16 * 1024;

/// Chave ou token. Não aparece em `Debug`, não pode ser serializado e é apagado da memória ao sair de uso.
#[derive(Clone)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Tudo que é preciso para assumir a configuração. Textos vazios viram `None`.
#[derive(Debug, Clone)]
pub struct LegacySetup {
    pub vps: Vec<VpsSetup>,
    pub guests: Vec<GuestSetup>,
    pub rules: Vec<RuleSetup>,
    pub tunnels: Vec<TunnelSetup>,
    pub routes: Vec<LegacyRoute>,
    pub credentials: Vec<CredentialSetup>,
    /// Sites não são importados, só contados.
    pub sites: u32,
}

/// Campos em branco vêm com o valor que o WG Manager usa na falta deles.
#[derive(Debug, Clone)]
pub struct VpsSetup {
    pub id: i64,
    pub name: String,
    pub host: String,
    pub ssh_port: u16,
    pub ssh_user: String,
    pub ssh_key_path: Option<String>,
    /// Identidade do servidor SSH, gravada no primeiro contato.
    pub ssh_host_key: Option<String>,
    pub wg_public_key: Option<String>,
    pub wg_private_key: Option<Secret>,
    /// Com a máscara, como no cadastro.
    pub wg_address: Option<String>,
    pub wg_listen_port: u16,
    pub wg_iface: String,
    pub pub_iface: String,
    /// Endereço do Proxmox no túnel. Sem ele, não há encaminhamento pelo servidor.
    pub gw_ip: Option<String>,
    pub gw_iface: String,
    pub lan_iface: String,
}

#[derive(Debug, Clone)]
pub struct GuestSetup {
    pub id: i64,
    pub vmid: u32,
    pub name: Option<String>,
    pub wg_public_key: Option<String>,
    pub wg_private_key: Option<Secret>,
    /// Com a máscara, como no cadastro.
    pub wg_address: Option<String>,
    pub vps_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// VPS → máquina com WireGuard próprio.
    Direct,
    /// VPS → Proxmox → máquina na rede local.
    Host,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleSource {
    Panel,
    Imported,
}

#[derive(Debug, Clone)]
pub struct RuleSetup {
    pub id: i64,
    pub vps_id: Option<i64>,
    pub guest_id: Option<i64>,
    pub vmid: Option<u32>,
    pub port: u16,
    pub protocols: Vec<Proto>,
    pub mode: Mode,
    pub target_ip: Option<String>,
    /// Igual a `port` quando o cadastro não informa.
    pub target_port: u16,
    pub description: Option<String>,
    pub enabled: bool,
    pub source: RuleSource,
}

#[derive(Debug, Clone)]
pub struct TunnelSetup {
    pub id: i64,
    pub guest_id: Option<i64>,
    pub name: String,
    /// Identificador no Cloudflare.
    pub tunnel_id: Option<String>,
    pub account_id: Option<String>,
    pub token: Option<Secret>,
    pub api_token: Option<Secret>,
    pub credential_id: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct CredentialSetup {
    pub id: i64,
    pub name: String,
    pub provider: String,
    pub account_id: Option<String>,
    pub api_token: Option<Secret>,
}

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("chave SSH fora da pasta do WG Manager ou acessada por link simbólico")]
    Outside,
    #[error("a chave SSH não é um arquivo comum")]
    NotAFile,
    #[error("arquivo da chave SSH grande demais")]
    TooLarge,
    #[error("o arquivo não contém uma chave privada SSH")]
    Invalid,
    #[error("sem acesso à chave SSH: {0}")]
    Io(#[from] std::io::Error),
}

pub fn read_secrets(path: &Path) -> Result<LegacySetup, LegacyError> {
    let db = open_checked(path)?;
    Ok(LegacySetup {
        vps: rows(&db, "SELECT * FROM vps ORDER BY id", |r| {
            Ok(VpsSetup {
                id: r.get("id")?,
                name: r.get("name")?,
                host: r.get("host")?,
                ssh_port: port(r, "ssh_port")?.unwrap_or(22),
                ssh_user: text_or(r, "ssh_user", "root")?,
                ssh_key_path: text(r, "ssh_key_path")?,
                ssh_host_key: text(r, "ssh_host_key")?,
                wg_public_key: text(r, "wg_public_key")?,
                wg_private_key: secret(r, "wg_private_key")?,
                wg_address: text(r, "wg_address")?,
                wg_listen_port: port(r, "wg_listen_port")?.unwrap_or(51820),
                wg_iface: text_or(r, "wg_interface", "wg0")?,
                pub_iface: text_or(r, "pub_interface", "ens3")?,
                gw_ip: text(r, "gw_ip")?,
                gw_iface: text_or(r, "gw_iface", "wg0")?,
                lan_iface: text_or(r, "lan_iface", "vmbr0")?,
            })
        })?,
        guests: rows(&db, "SELECT * FROM lxc ORDER BY id", |r| {
            Ok(GuestSetup {
                id: r.get("id")?,
                vmid: r.get("vmid")?,
                name: text(r, "name")?,
                wg_public_key: text(r, "wg_public_key")?,
                wg_private_key: secret(r, "wg_private_key")?,
                wg_address: text(r, "wg_address")?,
                vps_id: r.get("wg_vps_id")?,
            })
        })?,
        rules: rows(&db, "SELECT * FROM port_rules ORDER BY id", |r| {
            let public: u16 = r.get("port")?;
            Ok(RuleSetup {
                id: r.get("id")?,
                vps_id: r.get("vps_id")?,
                guest_id: r.get("lxc_id")?,
                vmid: r.get("vmid")?,
                port: public,
                protocols: protocols(text(r, "protocol")?.as_deref()),
                // Os modos da versão 1 eram todos diretos; o WG Manager os converte assim ao iniciar.
                mode: if text(r, "mode")?.as_deref() == Some("host") { Mode::Host } else { Mode::Direct },
                target_ip: text(r, "target_ip")?,
                target_port: port(r, "target_port")?.unwrap_or(public),
                description: text(r, "description")?,
                enabled: r.get::<_, Option<bool>>("enabled")?.unwrap_or(false),
                source: match text(r, "source")?.as_deref() {
                    Some("imported") => RuleSource::Imported,
                    _ => RuleSource::Panel,
                },
            })
        })?,
        tunnels: rows(&db, "SELECT * FROM cf_tunnels ORDER BY id", |r| {
            Ok(TunnelSetup {
                id: r.get("id")?,
                guest_id: r.get("lxc_id")?,
                name: r.get("name")?,
                tunnel_id: text(r, "tunnel_id")?,
                account_id: text(r, "account_id")?,
                token: secret(r, "token")?,
                api_token: secret(r, "api_token")?,
                credential_id: r.get("cred_id")?,
            })
        })?,
        routes: routes(&db)?,
        credentials: rows(&db, "SELECT * FROM api_credentials ORDER BY id", |r| {
            Ok(CredentialSetup {
                id: r.get("id")?,
                name: r.get("name")?,
                provider: r.get("provider")?,
                account_id: text(r, "account_id")?,
                api_token: secret(r, "api_token")?,
            })
        })?,
        sites: db.query_row("SELECT count(*) FROM sites", [], |r| r.get(0))?,
    })
}

fn text(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<String>> {
    Ok(row.get::<_, Option<String>>(column)?.filter(|value| !value.is_empty()))
}

fn text_or(row: &Row<'_>, column: &str, default: &str) -> rusqlite::Result<String> {
    Ok(text(row, column)?.unwrap_or_else(|| default.to_owned()))
}

fn secret(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<Secret>> {
    Ok(text(row, column)?.map(|value| Secret(Zeroizing::new(value))))
}

/// Zero conta como não informada, como no WG Manager.
fn port(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<u16>> {
    Ok(row.get::<_, Option<u16>>(column)?.filter(|port| *port != 0))
}

/// Lê a chave SSH de uma VPS. `base` é a pasta do WG Manager; `path`, o caminho cadastrado.
///
/// O caminho vem do banco, então não é confiável: só vale um arquivo comum dentro de `base`, sem links
/// simbólicos a partir dela.
pub fn read_ssh_key(base: &Path, path: &Path) -> Result<Secret, KeyError> {
    let path = base.join(path);
    let inside = path.strip_prefix(base).map_err(|_| KeyError::Outside)?;
    if !inside.components().all(|part| matches!(part, Component::Normal(_))) {
        return Err(KeyError::Outside);
    }
    // Se houver um link no caminho, o endereço real é outro.
    let expected = base.canonicalize()?.join(inside);
    if expected.canonicalize()? != expected {
        return Err(KeyError::Outside);
    }
    let found = std::fs::symlink_metadata(&expected)?;
    if !found.is_file() {
        return Err(KeyError::NotAFile);
    }
    let file = File::open(&expected)?;
    let opened = file.metadata()?;
    // Trocado por outro entre a conferência e a abertura.
    if (opened.dev(), opened.ino()) != (found.dev(), found.ino()) {
        return Err(KeyError::Outside);
    }
    // Espaço reservado de uma vez: crescer deixaria cópias da chave na memória.
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_KEY_BYTES + 1));
    file.take(MAX_KEY_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_KEY_BYTES {
        return Err(KeyError::TooLarge);
    }
    let key = std::str::from_utf8(&bytes).map_err(|_| KeyError::Invalid)?;
    if !key.contains("PRIVATE KEY") {
        return Err(KeyError::Invalid);
    }
    Ok(Secret(Zeroizing::new(key.to_owned())))
}
