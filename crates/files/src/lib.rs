//! Arquivos do servidor e dos containers.
//!
//! Cada operação roda em um processo próprio, que termina em seguida (veja [`worker`]). Em um
//! container, esse processo entra antes nos namespaces dele: passa a ter só os direitos e a ver só
//! os arquivos do container.

mod ops;
mod trash;
pub mod worker;

use serde::{Deserialize, Serialize};

pub use ops::{Rules, run};

/// Maior texto que o editor abre.
pub const MAX_TEXT: u64 = 1024 * 1024;
/// Maior parte de um envio.
pub const MAX_PART: u64 = 8 * 1024 * 1024;
/// Itens mostrados de uma pasta.
pub const MAX_ENTRIES: usize = 5000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum FileOp {
    List {
        path: String,
    },
    /// Discos e espaço.
    Disks,
    /// Texto para o editor.
    Read {
        path: String,
    },
    /// O conteúdo vem no corpo. Sem `version`, o arquivo não pode existir.
    Write {
        path: String,
        version: Option<String>,
    },
    /// O conteúdo vai no corpo da resposta.
    Download {
        path: String,
    },
    /// Uma parte do envio, no corpo. A que completa `size` põe o arquivo no lugar.
    Upload {
        dir: String,
        name: String,
        upload: String,
        offset: u64,
        size: u64,
        replace: bool,
    },
    CancelUpload {
        dir: String,
        upload: String,
    },
    CreateFolder {
        path: String,
    },
    Move {
        from: String,
        to: String,
    },
    Permissions {
        path: String,
        mode: u32,
    },
    Trash {
        path: String,
    },
    /// Lixeira do disco onde está `path`.
    TrashList {
        path: String,
    },
    Restore {
        path: String,
        id: String,
    },
    /// Apaga de vez um item, ou a lixeira inteira.
    Purge {
        path: String,
        id: Option<String>,
    },
}

impl FileOp {
    /// Nome para o registro de ações, e o caminho envolvido.
    pub fn describe(&self) -> (&'static str, &str) {
        match self {
            Self::List { path } => ("list", path),
            Self::Disks => ("disks", ""),
            Self::Read { path } => ("read", path),
            Self::Write { path, .. } => ("write", path),
            Self::Download { path } => ("download", path),
            Self::Upload { dir, .. } => ("upload", dir),
            Self::CancelUpload { dir, .. } => ("cancel_upload", dir),
            Self::CreateFolder { path } => ("create_folder", path),
            Self::Move { from, .. } => ("move", from),
            Self::Permissions { path, .. } => ("permissions", path),
            Self::Trash { path } => ("trash", path),
            Self::TrashList { path } => ("trash_list", path),
            Self::Restore { path, .. } => ("restore", path),
            Self::Purge { path, .. } => ("purge", path),
        }
    }

    pub fn is_read(&self) -> bool {
        matches!(
            self,
            Self::List { .. } | Self::Disks | Self::Read { .. } | Self::Download { .. } | Self::TrashList { .. }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Folder,
    File,
    Link,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    /// O atalho aponta para uma pasta, então dá para entrar nele.
    pub folder: bool,
    pub size: u64,
    /// Segundos desde 1970.
    pub modified: i64,
    pub mode: u32,
    pub owner: String,
    pub group: String,
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    pub path: String,
    pub kind: String,
    pub used: u64,
    pub free: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashEntry {
    pub id: String,
    pub path: String,
    pub at: i64,
    /// Versão anterior de um arquivo salvo, e não algo apagado.
    pub previous: bool,
    pub kind: Kind,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FileReply {
    Folder {
        path: String,
        entries: Vec<Entry>,
        truncated: bool,
        read_only: bool,
        free: u64,
        total: u64,
    },
    Text {
        path: String,
        text: String,
        version: String,
        mode: u32,
        read_only: bool,
    },
    /// O conteúdo vem depois, no corpo.
    Content {
        name: String,
        size: u64,
    },
    Saved {
        version: String,
    },
    Uploaded {
        received: u64,
        done: bool,
    },
    Trash {
        entries: Vec<TrashEntry>,
    },
    Disks {
        disks: Vec<Disk>,
    },
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileCode {
    InvalidPath,
    NotFound,
    Denied,
    Exists,
    NotFolder,
    IsFolder,
    TooLarge,
    Binary,
    /// O arquivo mudou desde que foi aberto.
    Changed,
    OtherDisk,
    NoSpace,
    ReadOnly,
    /// Dispositivo, socket ou outro item que não é arquivo nem pasta.
    Special,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileError {
    pub code: FileCode,
    pub detail: Option<String>,
}

impl FileError {
    pub fn new(code: FileCode) -> Self {
        Self { code, detail: None }
    }
}

impl From<FileCode> for FileError {
    fn from(code: FileCode) -> Self {
        Self::new(code)
    }
}

impl From<std::io::Error> for FileError {
    fn from(error: std::io::Error) -> Self {
        use std::io::ErrorKind as K;
        let code = match error.kind() {
            K::NotFound => FileCode::NotFound,
            K::PermissionDenied => FileCode::Denied,
            K::AlreadyExists | K::DirectoryNotEmpty => FileCode::Exists,
            K::NotADirectory => FileCode::NotFolder,
            K::IsADirectory => FileCode::IsFolder,
            K::CrossesDevices => FileCode::OtherDisk,
            K::StorageFull | K::QuotaExceeded => FileCode::NoSpace,
            K::ReadOnlyFilesystem => FileCode::ReadOnly,
            K::InvalidFilename | K::InvalidInput => FileCode::InvalidPath,
            _ => FileCode::Failed,
        };
        Self { code, detail: (code == FileCode::Failed).then(|| error.to_string()) }
    }
}

impl From<rustix::io::Errno> for FileError {
    fn from(error: rustix::io::Errno) -> Self {
        std::io::Error::from(error).into()
    }
}
