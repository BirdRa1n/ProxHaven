//! Conferência da permissão com o próprio Proxmox.
//!
//! A parte web já confere, mas invadi-la não pode bastar para usar este serviço.

use std::io;

use protocol::TicketWire;
use protocol::tools::{Place, ToolCode, ToolOp};
use pve_client::{PveClient, PveError, Secret, Ticket};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::{Error as PemError, PemObject};

use crate::{Config, Refusal};

pub const ROOT: &str = "root@pam";

fn needs_root(op: &ToolOp) -> bool {
    match op {
        // Instalar uma versão é rodar código novo como root.
        ToolOp::HostNet { .. } | ToolOp::Update { .. } => true,
        ToolOp::Files { place, .. } => *place == Place::Host,
        ToolOp::Docker { .. } | ToolOp::Usage { .. } | ToolOp::Updates => false,
    }
}

/// Conta escrita dentro do ticket, que o Proxmox assina. O campo `userid` do pedido é só uma alegação.
fn signed_user(ticket: &str) -> Option<&str> {
    ticket.strip_prefix("PVE:")?.split(':').next()
}

pub async fn require(auth: TicketWire, op: &ToolOp, config: &Config) -> Result<(), Refusal> {
    if signed_user(&auth.ticket) != Some(&auth.userid) {
        return Err(ToolCode::Forbidden.into());
    }
    let internal = |error: PveError| {
        tracing::error!(%error, "não foi possível conferir a permissão");
        Refusal::from(ToolCode::Internal)
    };
    let pve = PveClient::new(config.pve_url.clone(), certificate(config)?).map_err(internal)?;
    let user = auth.userid.clone();
    let ticket = Ticket::from_parts(auth.userid, Secret::new(auth.ticket), Secret::new(auth.csrf));
    match pve.permissions(&ticket).await {
        Ok(permissions) if permissions.has("/", "Sys.Modify") => {}
        Ok(_) | Err(PveError::Unauthorized | PveError::Forbidden) => {
            tracing::warn!(user, "operação recusada: exige Sys.Modify em /");
            return Err(ToolCode::Forbidden.into());
        }
        Err(error) => return Err(internal(error)),
    }
    if needs_root(op) && user != ROOT {
        tracing::warn!(user, "operação recusada: exige {ROOT}");
        return Err(ToolCode::RootOnly.into());
    }
    Ok(())
}

fn certificate(config: &Config) -> Result<Vec<u8>, Refusal> {
    for path in &config.certificates {
        match CertificateDer::from_pem_file(path) {
            Ok(leaf) => return Ok(leaf.to_vec()),
            Err(PemError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::error!(path = %path.display(), %error, "certificado do Proxmox ilegível");
                return Err(ToolCode::Internal.into());
            }
        }
    }
    tracing::error!("nenhum certificado do Proxmox encontrado");
    Err(ToolCode::Internal.into())
}

#[cfg(test)]
mod tests {
    use super::signed_user;

    #[test]
    fn the_account_comes_from_the_ticket() {
        assert_eq!(signed_user("PVE:root@pam:65A1B2C3::assinatura"), Some("root@pam"));
        assert_eq!(signed_user("PVE:!tfa!x:65A1B2C3::assinatura"), Some("!tfa!x"));
        assert_eq!(signed_user("outro:root@pam:1::x"), None);
    }
}
