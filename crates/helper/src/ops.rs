use std::io;

use legacy::LegacyData;
use protocol::{HelperError, Request, Response, TicketWire};
use pve_client::{PveClient, PveError, Secret, Ticket};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::{Error as PemError, PemObject};

use crate::Config;

pub async fn handle(request: Request, config: &Config) -> Response {
    let result = match request {
        Request::Status => Ok(Response::Status { version: env!("CARGO_PKG_VERSION").into() }),
        Request::ProxmoxCertificate => certificate(config).map(|leaf_der| Response::Certificate { leaf_der }),
        Request::LegacySnapshot { auth } => legacy_snapshot(auth, config).await.map(Response::Legacy),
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
    Ok(LegacyData::default())
}
