//! Lixeira de cada disco: `.proxhaven-trash` na raiz dele, para que apagar seja só renomear.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rustix::fs::{Access, AtFlags, CWD, accessat};
use serde::{Deserialize, Serialize};

use crate::ops::{Rules, kind_of, rename_new, small};
use crate::{FileCode, FileError, TrashEntry};

pub const NAME: &str = ".proxhaven-trash";
/// Versões anteriores guardadas de cada arquivo.
const VERSIONS: usize = 10;

#[derive(Serialize, Deserialize)]
struct Note {
    path: String,
    at: i64,
    previous: bool,
}

pub struct Trash<'a>(pub &'a Rules);

/// Raiz do disco onde está a pasta. Num disco emprestado a um container, a raiz pode ser de outro dono:
/// vale então a pasta mais alta em que ainda dá para escrever.
fn disk_root(dir: &Path, ceiling: Option<&Path>) -> io::Result<PathBuf> {
    let device = fs::metadata(dir)?.dev();
    let mut root = dir;
    while let Some(parent) = root.parent() {
        let writable = accessat(CWD, parent, Access::WRITE_OK, AtFlags::EACCESS).is_ok();
        if Some(root) == ceiling || !writable || fs::metadata(parent)?.dev() != device {
            break;
        }
        root = parent;
    }
    Ok(root.to_owned())
}

pub fn inside(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str() == NAME)
}

/// Desfaz a reserva quando o item não chegou a entrar.
fn release(item: &Path) {
    if let Some(entry) = item.parent() {
        let _ = fs::remove_dir_all(entry);
    }
}

impl Trash<'_> {
    /// Pasta da lixeira. Uma que outra pessoa tenha criado no lugar não é usada.
    fn folder(&self, dir: &Path, create: bool) -> Result<Option<PathBuf>, FileError> {
        let trash = disk_root(dir, self.0.ceiling.as_deref())?.join(NAME);
        if create {
            match DirBuilder::new().mode(0o700).create(&trash) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
                _ => {}
            }
        }
        let found = match fs::symlink_metadata(&trash) {
            Ok(found) => found,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let ours = found.is_dir() && found.uid() == rustix::process::geteuid().as_raw() && found.mode() & 0o077 == 0;
        if ours { Ok(Some(trash)) } else { Err(FileCode::Denied.into()) }
    }

    /// Reserva um lugar na lixeira e devolve onde pôr o item.
    fn slot(&self, path: &Path, previous: bool) -> Result<PathBuf, FileError> {
        let parent = path.parent().ok_or(FileCode::InvalidPath)?;
        let trash = self.folder(parent, true)?.ok_or(FileCode::Failed)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let note = Note { path: path.to_string_lossy().into_owned(), at: now.as_secs() as i64, previous };
        let entry = trash.join(format!("{:x}-{:x}", now.as_nanos(), std::process::id()));
        DirBuilder::new().mode(0o700).create(&entry)?;
        fs::write(entry.join("note.json"), serde_json::to_vec(&note).map_err(io::Error::from)?)?;
        Ok(entry.join("item"))
    }

    pub fn put(&self, path: &Path) -> Result<(), FileError> {
        if inside(path) {
            return Err(FileCode::InvalidPath.into());
        }
        // A raiz de um disco montado não cabe na lixeira dele, nem pode sair do lugar.
        let item = self.slot(path, false)?;
        fs::rename(path, &item).map_err(|error| {
            release(&item);
            error.into()
        })
    }

    /// Guarda a versão atual sem tirá-la do lugar: quem chamou vai trocá-la em seguida.
    pub fn keep(&self, path: &Path) -> Result<(), FileError> {
        let item = self.slot(path, true)?;
        if let Err(error) = fs::hard_link(path, &item).or_else(|_| fs::copy(path, &item).map(drop)) {
            release(&item);
            return Err(error.into());
        }
        let text = path.to_string_lossy();
        let old = self.list(path.parent().unwrap_or(path))?.into_iter().filter(|e| e.previous && e.path == text);
        for entry in old.skip(VERSIONS) {
            self.purge(path.parent().unwrap_or(path), Some(&entry.id))?;
        }
        Ok(())
    }

    /// Do mais novo para o mais antigo.
    pub fn list(&self, dir: &Path) -> Result<Vec<TrashEntry>, FileError> {
        let Some(trash) = self.folder(dir, false)? else { return Ok(Vec::new()) };
        let mut entries = Vec::new();
        for entry in fs::read_dir(trash)? {
            let entry = entry?;
            let read = || -> Option<TrashEntry> {
                let note: Note = serde_json::from_slice(&small(&entry.path().join("note.json")).ok()?).ok()?;
                let item = fs::symlink_metadata(entry.path().join("item")).ok()?;
                Some(TrashEntry {
                    id: entry.file_name().into_string().ok()?,
                    path: note.path,
                    at: note.at,
                    previous: note.previous,
                    kind: kind_of(item.file_type()),
                    size: item.len(),
                })
            };
            entries.extend(read());
        }
        entries.sort_by(|a, b| b.id.len().cmp(&a.id.len()).then_with(|| b.id.cmp(&a.id)));
        Ok(entries)
    }

    fn entry(&self, dir: &Path, id: &str) -> Result<PathBuf, FileError> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return Err(FileCode::InvalidPath.into());
        }
        let path = self.folder(dir, false)?.ok_or(FileCode::NotFound)?.join(id);
        if fs::symlink_metadata(&path)?.is_dir() { Ok(path) } else { Err(FileCode::NotFound.into()) }
    }

    /// Caminho de onde o item saiu.
    pub fn origin(&self, dir: &Path, id: &str) -> Result<String, FileError> {
        let note: Note =
            serde_json::from_slice(&small(&self.entry(dir, id)?.join("note.json"))?).map_err(io::Error::from)?;
        Ok(note.path)
    }

    /// Põe o item em `to`, que não pode existir.
    pub fn restore(&self, dir: &Path, id: &str, to: &Path) -> Result<(), FileError> {
        let entry = self.entry(dir, id)?;
        rename_new(&entry.join("item"), to)?;
        Ok(fs::remove_dir_all(entry)?)
    }

    pub fn purge(&self, dir: &Path, id: Option<&str>) -> Result<(), FileError> {
        let target = match id {
            Some(id) => self.entry(dir, id)?,
            None => match self.folder(dir, false)? {
                Some(trash) => trash,
                None => return Ok(()),
            },
        };
        Ok(fs::remove_dir_all(target)?)
    }
}
