use std::io;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use legacy::{LegacyData, LegacyError};
use protocol::{HelperError, Request, Response, TicketWire};
use pve_client::{PveClient, PveError, Secret, Ticket};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::{Error as PemError, PemObject};
use tokio::process::Command;
use tokio::time::timeout;

use crate::Config;
use crate::net::Net;

const NAT_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn handle(request: Request, config: &Config, net: Option<&Arc<Net>>) -> Response {
    let result = match request {
        Request::Status => Ok(Response::Status { version: env!("CARGO_PKG_VERSION").into() }),
        Request::ProxmoxCertificate => certificate(config).map(|leaf_der| Response::Certificate { leaf_der }),
        Request::LegacySnapshot { auth } => legacy_snapshot(auth, config).await.map(Response::Legacy),
        Request::Network { auth, request } => {
            let user = auth.userid.clone();
            if let Err(code) = require_admin(auth, config).await {
                return Response::Error { code };
            }
            let Some(net) = net else { return Response::Error { code: HelperError::Internal } };
            return match net.handle(&user, request).await {
                Ok(reply) => Response::Network(reply),
                Err(refusal) => Response::NetworkRefused { code: refusal.code, detail: refusal.detail },
            };
        }
    };
    result.unwrap_or_else(|code| Response::Error { code })
}

fn certificate(config: &Config) -> Result<Vec<u8>, HelperError> {
    for path in &config.certificates {
        match CertificateDer::from_pem_file(path) {
            Ok(leaf) => return Ok(leaf.to_vec()),
            Err(PemError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::error!(path = %path.display(), %error, "certificado do Proxmox ilegível");
                return Err(HelperError::Internal);
            }
        }
    }
    tracing::error!("nenhum certificado do Proxmox encontrado");
    Err(HelperError::Internal)
}

/// Confirma com o próprio Proxmox que o ticket é de um administrador.
///
/// A parte web já confere, mas invadi-la não pode bastar para usar o serviço root.
async fn require_admin(auth: TicketWire, config: &Config) -> Result<(), HelperError> {
    let internal = |error: PveError| {
        tracing::error!(%error, "não foi possível conferir a permissão");
        HelperError::Internal
    };
    let pve = PveClient::new(config.pve_url.clone(), certificate(config)?).map_err(internal)?;
    let user = auth.userid.clone();
    let ticket = Ticket::from_parts(auth.userid, Secret::new(auth.ticket), Secret::new(auth.csrf));
    match pve.permissions(&ticket).await {
        Ok(permissions) if permissions.has("/", "Sys.Modify") => Ok(()),
        Ok(_) | Err(PveError::Unauthorized | PveError::Forbidden) => {
            tracing::warn!(user, "operação recusada: exige Sys.Modify em /");
            Err(HelperError::Forbidden)
        }
        Err(error) => Err(internal(error)),
    }
}

async fn legacy_snapshot(auth: TicketWire, config: &Config) -> Result<LegacyData, HelperError> {
    require_admin(auth, config).await?;
    let (source, work_dir) = (config.legacy_db.clone(), config.work_dir.clone());
    let (data, nat) =
        tokio::join!(tokio::task::spawn_blocking(move || read_copy(&source, &work_dir)), host_nat(&config.nat_command));
    let mut data = data.map_err(|_| HelperError::Internal)??;
    data.host_rules = legacy::parse_nat(&nat?);
    Ok(data)
}

/// A cópia contém segredos: fica em uma pasta só do root e é apagada em qualquer caso.
fn read_copy(source: &Path, work_dir: &Path) -> Result<LegacyData, HelperError> {
    let dir = tempfile::Builder::new().prefix("proxhaven-").tempdir_in(work_dir).map_err(|error| {
        tracing::error!(%error, "não foi possível criar a pasta temporária");
        HelperError::Internal
    })?;
    let copy = dir.path().join("data.db");
    legacy::snapshot(source, &copy).and_then(|()| legacy::read(&copy)).map_err(|error| match error {
        LegacyError::NotFound => HelperError::NotInstalled,
        LegacyError::UnsupportedSchema => HelperError::UnsupportedSchema,
        error @ (LegacyError::Sqlite(_) | LegacyError::Io(_)) => {
            tracing::error!(%error, "falha ao ler o banco do WG Manager");
            HelperError::Internal
        }
    })
}

/// Executa o comando da configuração, sem shell e sem argumentos vindos do pedido.
async fn host_nat(command: &[String]) -> Result<String, HelperError> {
    let (program, args) = command.split_first().ok_or(HelperError::Internal)?;
    let run = Command::new(program).args(args).stdin(Stdio::null()).kill_on_drop(true).output();
    match timeout(NAT_TIMEOUT, run).await {
        Ok(Ok(output)) if output.status.success() => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        Ok(Ok(output)) => {
            tracing::error!(status = %output.status, "o comando que lista as regras de NAT falhou");
            Err(HelperError::Internal)
        }
        Ok(Err(error)) => {
            tracing::error!(%error, "não foi possível listar as regras de NAT");
            Err(HelperError::Internal)
        }
        Err(_) => Err(HelperError::Internal),
    }
}
