//! Criptografia dos segredos guardados no banco, com a chave mestra em um arquivo à parte.

use std::fs::{self, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use pve_client::Secret;
use zeroize::Zeroizing;

use crate::store;

const KEY_LEN: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    /// Criar outra chave tornaria os segredos do banco irrecuperáveis sem aviso.
    #[error("a chave mestra sumiu, mas há um banco que depende dela; restaure a cópia da chave")]
    KeyLost,
    #[error("a chave mestra está danificada; restaure a cópia da chave")]
    KeyInvalid,
    #[error("a chave mestra pode ser lida por outros usuários; a permissão deve ser 0600")]
    KeyExposed,
    #[error("segredo alterado, de outro registro ou de outra chave mestra")]
    Tampered,
    #[error("falha ao criptografar")]
    Crypto,
    #[error("sem acesso à chave mestra: {0}")]
    Io(#[from] io::Error),
}

/// Cifra com AES-256-GCM. Cada segredo só abre com o mesmo `owner` usado para guardar.
#[derive(Debug)]
pub struct Vault(RandomizedNonceKey);

impl Vault {
    /// Lê a chave mestra. Só cria uma se não houver banco em `store_dir`.
    pub fn open(key_file: &Path, store_dir: &Path) -> Result<Self, VaultError> {
        let text = match fs::read_to_string(key_file) {
            Ok(text) => Zeroizing::new(text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if store_dir.join(store::FILE).try_exists()? {
                    return Err(VaultError::KeyLost);
                }
                create_key(key_file)?
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidData => return Err(VaultError::KeyInvalid),
            Err(e) => return Err(e.into()),
        };
        if fs::metadata(key_file)?.permissions().mode() & 0o077 != 0 {
            return Err(VaultError::KeyExposed);
        }
        let key = Zeroizing::new(BASE64_STANDARD.decode(text.trim()).map_err(|_| VaultError::KeyInvalid)?);
        RandomizedNonceKey::new(&AES_256_GCM, &key).map(Self).map_err(|_| VaultError::KeyInvalid)
    }

    /// Devolve o nonce aleatório seguido do texto cifrado.
    pub fn seal(&self, owner: &str, plain: &Secret) -> Result<Vec<u8>, VaultError> {
        let mut text = Zeroizing::new(plain.expose().as_bytes().to_vec());
        let nonce =
            self.0.seal_in_place_append_tag(Aad::from(owner.as_bytes()), &mut *text).map_err(|_| VaultError::Crypto)?;
        Ok([nonce.as_ref().as_slice(), &text].concat())
    }

    pub fn open_sealed(&self, owner: &str, sealed: &[u8]) -> Result<Secret, VaultError> {
        let (nonce, text) = sealed.split_first_chunk::<NONCE_LEN>().ok_or(VaultError::Tampered)?;
        let mut text = Zeroizing::new(text.to_vec());
        let plain = self
            .0
            .open_in_place(Nonce::assume_unique_for_key(*nonce), Aad::from(owner.as_bytes()), &mut text)
            .map_err(|_| VaultError::Tampered)?;
        str::from_utf8(plain).map(Secret::new).map_err(|_| VaultError::Tampered)
    }
}

/// O arquivo aparece já completo: uma queda no meio não deixa uma chave pela metade.
fn create_key(path: &Path) -> Result<Zeroizing<String>, VaultError> {
    let dir = path.parent().ok_or(VaultError::KeyInvalid)?;
    fs::create_dir_all(dir)?;
    let mut key = Zeroizing::new([0; KEY_LEN]);
    aws_lc_rs::rand::fill(&mut *key).map_err(|_| VaultError::Crypto)?;
    let text = Zeroizing::new(BASE64_STANDARD.encode(*key) + "\n");
    let mut file = tempfile::Builder::new().permissions(Permissions::from_mode(0o600)).tempfile_in(dir)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|e| e.error)?;
    fs::File::open(dir)?.sync_all()?;
    Ok(text)
}
