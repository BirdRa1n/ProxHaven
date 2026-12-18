//! Certificado HTTPS do painel.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::sync::Arc;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

use crate::Config;

/// Certificado e chave, em PEM. Sem certificado próprio na configuração, gera um e o reaproveita.
pub fn load_or_create(config: &Config) -> io::Result<(Vec<u8>, Vec<u8>)> {
    if let (Some(cert), Some(key)) = (&config.tls_cert, &config.tls_key) {
        return Ok((fs::read(cert)?, fs::read(key)?));
    }
    if config.tls_cert.is_some() || config.tls_key.is_some() {
        return Err(io::Error::other("informe tls_cert e tls_key juntos"));
    }
    let dir = config.data_dir.join("tls");
    let (cert_path, key_path) = (dir.join("cert.pem"), dir.join("key.pem"));
    if cert_path.exists() && key_path.exists() {
        return Ok((fs::read(cert_path)?, fs::read(key_path)?));
    }

    let mut names = vec!["localhost".to_owned(), config.listen.ip().to_string()];
    names.extend(fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_owned()).filter(|h| !h.is_empty()));
    let generated = rcgen::generate_simple_self_signed(names).map_err(io::Error::other)?;
    let (cert, key) = (generated.cert.pem(), generated.signing_key.serialize_pem());
    DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    for (path, text) in [(&key_path, &key), (&cert_path, &cert)] {
        let mut file = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
        file.write_all(text.as_bytes())?;
    }
    Ok((cert.into(), key.into()))
}

pub fn server_config(cert: &[u8], key: &[u8]) -> Result<rustls::ServerConfig, Box<dyn std::error::Error>> {
    let chain = CertificateDer::pem_slice_iter(cert).collect::<Result<Vec<_>, _>>()?;
    let key = PrivateKeyDer::from_pem_slice(key)?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(chain, key)?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(config)
}
