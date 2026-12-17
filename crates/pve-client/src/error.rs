use std::error::Error as StdError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PveError {
    #[error("credenciais ou sessão recusadas pelo Proxmox")]
    Unauthorized,
    #[error("sem permissão no Proxmox")]
    Forbidden,
    #[error("não encontrado no Proxmox")]
    NotFound,
    #[error("o Proxmox não respondeu")]
    Unreachable,
    #[error("o certificado do Proxmox não é o esperado")]
    CertificateMismatch,
    #[error("o Proxmox respondeu com erro {status}: {message}")]
    Api { status: u16, message: String },
}

impl PveError {
    pub(crate) fn from_status(status: u16, message: String) -> Self {
        match status {
            401 => Self::Unauthorized,
            403 => Self::Forbidden,
            404 => Self::NotFound,
            // O Proxmox responde 500 quando a configuração da máquina não existe mais.
            500 if message.contains("does not exist") => Self::NotFound,
            // pveproxy sem o pvedaemon atrás, durante uma reinicialização.
            502 | 503 | 595..=599 => Self::Unreachable,
            _ => Self::Api { status, message },
        }
    }

    /// Classifica falhas de conexão percorrendo as causas do erro.
    pub(crate) fn from_transport(error: &(dyn StdError + 'static)) -> Self {
        let mut current = Some(error);
        while let Some(error) = current {
            if is_certificate_error(error) {
                return Self::CertificateMismatch;
            }
            current = error.source();
        }
        Self::Unreachable
    }
}

fn is_certificate_error(error: &(dyn StdError + 'static)) -> bool {
    if let Some(io) = error.downcast_ref::<std::io::Error>() {
        return io.get_ref().is_some_and(|inner| is_certificate_error(inner));
    }
    matches!(error.downcast_ref(), Some(rustls::Error::InvalidCertificate(_)))
}
