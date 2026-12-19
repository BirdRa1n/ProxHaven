use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File, FileType, Metadata, OpenOptions, Permissions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt, fchown};
use std::path::{Component, Path, PathBuf};

use rustix::fs::{CWD, OFlags, RenameFlags, renameat_with, statvfs};

use crate::trash::{self, Trash};
use crate::{Disk, Entry, FileCode, FileError, FileOp, FileReply, Kind, MAX_ENTRIES, MAX_PART, MAX_TEXT};

const MAX_PATH: usize = 4096;

/// Pastas com tratamento próprio. Valem para o caminho real, depois de seguir os atalhos.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    pub hidden: Vec<PathBuf>,
    pub read_only: Vec<PathBuf>,
    /// A lixeira não fica acima desta pasta. Sem ela, fica na raiz do disco.
    pub ceiling: Option<PathBuf>,
}

impl Rules {
    /// Sistemas de arquivos do kernel: ler é inofensivo, escrever muda o sistema.
    fn kernel() -> Vec<PathBuf> {
        ["/proc", "/sys", "/dev"].map(PathBuf::from).into()
    }

    pub fn guest() -> Self {
        Self { read_only: Self::kernel(), ..Self::default() }
    }

    pub fn host() -> Self {
        let hidden = ["/var/lib/proxhaven", "/var/lib/proxhaven-helper", "/var/lib/proxhaven-tools", "/run/proxhaven"];
        let more = ["/run/proxhaven-helper", "/run/proxhaven-tools", "/etc/pve/priv"];
        let mut read_only = Self::kernel();
        read_only.push("/etc/pve".into());
        Self { hidden: hidden.into_iter().chain(more).map(PathBuf::from).collect(), read_only, ceiling: None }
    }

    fn visible(&self, path: &Path) -> Result<(), FileError> {
        if self.hidden.iter().any(|p| path.starts_with(p)) { Err(FileCode::Denied.into()) } else { Ok(()) }
    }

    fn fixed(&self, path: &Path) -> bool {
        self.read_only.iter().any(|p| path.starts_with(p))
    }

    /// Mudar uma pasta que contém outra protegida também a mudaria.
    fn writable(&self, path: &Path) -> Result<(), FileError> {
        self.visible(path)?;
        let holds = |p: &PathBuf| p.starts_with(path);
        if self.fixed(path) || self.hidden.iter().any(holds) || self.read_only.iter().any(holds) {
            return Err(FileCode::ReadOnly.into());
        }
        Ok(())
    }
}

/// Executa a operação. `body` traz o conteúdo enviado; em downloads, o arquivo volta aberto.
pub fn run(op: FileOp, rules: &Rules, body: &mut dyn Read) -> Result<(FileReply, Option<File>), FileError> {
    let reply = match op {
        FileOp::List { path } => list(&followed(&path, rules)?, rules)?,
        FileOp::Read { path } => read(&followed(&path, rules)?, rules)?,
        FileOp::Download { path } => {
            let path = followed(&path, rules)?;
            let (file, found) = open(&path)?;
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            return Ok((FileReply::Content { name, size: found.len() }, Some(file)));
        }
        FileOp::Write { path, version } => {
            let path = match version {
                Some(_) => followed(&path, rules)?,
                None => placed(&path, rules)?,
            };
            rules.writable(&path)?;
            write(&path, version.as_deref(), rules, body)?
        }
        FileOp::Upload { dir, name, upload, offset, size, replace } => {
            let target = placed(&join(&dir, &name)?, rules)?;
            rules.writable(&target)?;
            self::upload(&target, &part(&target, &upload)?, (offset, size), replace, rules, body)?
        }
        FileOp::CancelUpload { dir, upload } => {
            let target = placed(&join(&dir, "x")?, rules)?;
            match fs::remove_file(part(&target, &upload)?) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                _ => FileReply::Done,
            }
        }
        FileOp::Disks => FileReply::Disks { disks: disks()? },
        FileOp::CreateFolder { path } => {
            let path = placed(&path, rules)?;
            rules.writable(&path)?;
            fs::create_dir(&path)?;
            inherit_owner(&File::open(&path)?, &path)?;
            FileReply::Done
        }
        FileOp::Move { from, to } => {
            let (from, to) = (placed(&from, rules)?, placed(&to, rules)?);
            rules.writable(&from)?;
            rules.writable(&to)?;
            if trash::inside(&from) || trash::inside(&to) {
                return Err(FileCode::InvalidPath.into());
            }
            rename_new(&from, &to)?;
            FileReply::Done
        }
        FileOp::Permissions { path, mode } => {
            let path = followed(&path, rules)?;
            rules.writable(&path)?;
            fs::set_permissions(&path, Permissions::from_mode(mode & 0o7777))?;
            FileReply::Done
        }
        FileOp::Trash { path } => {
            let path = placed(&path, rules)?;
            rules.writable(&path)?;
            Trash(rules).put(&path)?;
            FileReply::Done
        }
        FileOp::TrashList { path } => FileReply::Trash { entries: Trash(rules).list(&followed(&path, rules)?)? },
        FileOp::Restore { path, id } => {
            let dir = followed(&path, rules)?;
            let to = placed(&Trash(rules).origin(&dir, &id)?, rules)?;
            rules.writable(&to)?;
            Trash(rules).restore(&dir, &id, &to)?;
            FileReply::Done
        }
        FileOp::Purge { path, id } => {
            Trash(rules).purge(&followed(&path, rules)?, id.as_deref())?;
            FileReply::Done
        }
    };
    Ok((reply, None))
}

/// Caminho absoluto, sem `..`. Quem sobe de pasta é a interface, que mostra para onde foi.
fn checked(path: &str) -> Result<&Path, FileError> {
    let path = Path::new(path);
    let plain = path.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
    if !path.is_absolute()
        || !plain
        || path.as_os_str().len() > MAX_PATH
        || path.as_os_str().as_encoded_bytes().contains(&0)
    {
        return Err(FileCode::InvalidPath.into());
    }
    Ok(path)
}

/// Caminho real, seguindo também o último atalho.
fn followed(path: &str, rules: &Rules) -> Result<PathBuf, FileError> {
    let path = fs::canonicalize(checked(path)?)?;
    rules.visible(&path)?;
    Ok(path)
}

/// Pasta real mais o nome: o último item pode não existir, e um atalho é tratado como atalho.
fn placed(path: &str, rules: &Rules) -> Result<PathBuf, FileError> {
    let path = checked(path)?;
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(FileCode::InvalidPath.into());
    };
    let parent = fs::canonicalize(parent)?;
    if !parent.is_dir() {
        return Err(FileCode::NotFolder.into());
    }
    let path = parent.join(name);
    rules.visible(&path)?;
    Ok(path)
}

fn join(dir: &str, name: &str) -> Result<String, FileError> {
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        return Err(FileCode::InvalidPath.into());
    }
    Ok(format!("{}/{name}", dir.trim_end_matches('/')))
}

pub(crate) fn kind_of(kind: FileType) -> Kind {
    if kind.is_dir() {
        Kind::Folder
    } else if kind.is_file() {
        Kind::File
    } else if kind.is_symlink() {
        Kind::Link
    } else {
        Kind::Other
    }
}

/// Lê um arquivo pequeno. O container controla o que há nele: não pode travar nem esgotar a memória.
pub(crate) fn small(path: &Path) -> Result<Vec<u8>, FileError> {
    let mut bytes = Vec::new();
    open(path)?.0.take(MAX_TEXT).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Nomes de `/etc/passwd` ou `/etc/group`, por número.
fn names(file: &str) -> HashMap<u32, String> {
    let text = small(Path::new(file)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let row = |line: &str| {
        let mut fields = line.split(':');
        let name = fields.next()?.to_owned();
        Some((fields.nth(1)?.parse().ok()?, name))
    };
    text.lines().filter_map(row).collect()
}

fn list(path: &Path, rules: &Rules) -> Result<FileReply, FileError> {
    let (users, groups) = (names("/etc/passwd"), names("/etc/group"));
    let name_of = |names: &HashMap<u32, String>, id: u32| names.get(&id).cloned().unwrap_or_else(|| id.to_string());
    let (mut entries, mut truncated) = (Vec::new(), false);
    for item in fs::read_dir(path)? {
        let item = item?;
        // Um nome que não é texto não teria como voltar igual do navegador.
        let Ok(name) = item.file_name().into_string() else { continue };
        if name == trash::NAME || is_part(&name) || rules.visible(&item.path()).is_err() {
            continue;
        }
        if entries.len() == MAX_ENTRIES {
            truncated = true;
            break;
        }
        let Ok(found) = item.metadata() else { continue };
        let kind = kind_of(found.file_type());
        let link = kind == Kind::Link;
        entries.push(Entry {
            folder: kind == Kind::Folder || link && fs::metadata(item.path()).is_ok_and(|m| m.is_dir()),
            target: link.then(|| fs::read_link(item.path()).unwrap_or_default().to_string_lossy().into_owned()),
            name,
            kind,
            size: if kind == Kind::File { found.len() } else { 0 },
            modified: found.mtime(),
            mode: found.mode() & 0o7777,
            owner: name_of(&users, found.uid()),
            group: name_of(&groups, found.gid()),
        });
    }
    entries.sort_by(|a, b| {
        b.folder
            .cmp(&a.folder)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then(a.name.cmp(&b.name))
    });
    let space = statvfs(path)?;
    Ok(FileReply::Folder {
        path: path.to_string_lossy().into_owned(),
        entries,
        truncated,
        read_only: rules.fixed(path),
        free: space.f_bavail * space.f_frsize,
        total: space.f_blocks * space.f_frsize,
    })
}

/// Abre só arquivos comuns. Um FIFO ou dispositivo poderia travar ou ter efeito ao ser lido.
fn open(path: &Path) -> Result<(File, Metadata), FileError> {
    let flags = (OFlags::NONBLOCK | OFlags::NOCTTY).bits() as i32;
    let before = fs::metadata(path)?.file_type();
    if before.is_dir() {
        return Err(FileCode::IsFolder.into());
    }
    if before.is_fifo() || before.is_socket() || before.is_block_device() || before.is_char_device() {
        return Err(FileCode::Special.into());
    }
    let file = OpenOptions::new().read(true).custom_flags(flags).open(path)?;
    let found = file.metadata()?;
    if found.is_file() { Ok((file, found)) } else { Err(FileCode::Special.into()) }
}

/// Discos de verdade. Os de rede ficam de fora: um servidor fora do ar travaria a leitura.
const DISKS: [&str; 12] =
    ["ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "f2fs", "bcachefs", "vfat", "exfat", "ntfs3", "fuseblk"];

/// Pontos de montagem do texto de `/proc/…/mounts`, na ordem em que foram montados.
pub(crate) fn mounts(text: &str) -> Vec<(String, String)> {
    let row = |line: &str| {
        let mut fields = line.split(' ').skip(1);
        let path = fields.next()?.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\");
        let kind = fields.next()?;
        DISKS.contains(&kind).then(|| (path, kind.to_owned()))
    };
    text.lines().filter_map(row).collect()
}

fn disks() -> Result<Vec<Disk>, FileError> {
    let mut bytes = Vec::new();
    File::open("/proc/1/mounts")?.take(MAX_TEXT).read_to_end(&mut bytes)?;
    let (mut seen, mut disks) = (HashSet::new(), Vec::new());
    for (path, kind) in mounts(&String::from_utf8_lossy(&bytes)) {
        // O mesmo disco montado em vários lugares aparece uma vez, no primeiro.
        let Ok(found) = fs::metadata(&path) else { continue };
        if !found.is_dir() || !seen.insert(found.dev()) {
            continue;
        }
        let Ok(space) = statvfs(Path::new(&path)) else { continue };
        let used = (space.f_blocks - space.f_bfree) * space.f_frsize;
        disks.push(Disk { path, kind, used, free: space.f_bavail * space.f_frsize });
    }
    Ok(disks)
}

fn version(found: &Metadata) -> String {
    let mut hash = DefaultHasher::new();
    (found.dev(), found.ino(), found.len(), found.mtime(), found.mtime_nsec(), found.ctime(), found.ctime_nsec())
        .hash(&mut hash);
    format!("{:016x}", hash.finish())
}

fn read(path: &Path, rules: &Rules) -> Result<FileReply, FileError> {
    let (file, found) = open(path)?;
    let mut bytes = Vec::new();
    // Arquivos de /proc dizem ter tamanho zero: o limite vale para o que foi lido.
    file.take(MAX_TEXT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_TEXT {
        return Err(FileCode::TooLarge.into());
    }
    if bytes.contains(&0) {
        return Err(FileCode::Binary.into());
    }
    Ok(FileReply::Text {
        path: path.to_string_lossy().into_owned(),
        text: String::from_utf8(bytes).map_err(|_| FileCode::Binary)?,
        version: version(&found),
        mode: found.mode() & 0o7777,
        read_only: rules.writable(path).is_err(),
    })
}

fn write(path: &Path, expected: Option<&str>, rules: &Rules, body: &mut dyn Read) -> Result<FileReply, FileError> {
    match expected {
        Some(expected) if version(&open(path)?.1) != expected => return Err(FileCode::Changed.into()),
        None if fs::symlink_metadata(path).is_ok() => return Err(FileCode::Exists.into()),
        _ => {}
    }
    let part = part(path, &format!("{:032x}", std::process::id()))?;
    let mut save = || {
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part)?;
        if io::copy(&mut body.take(MAX_TEXT + 1), &mut file)? > MAX_TEXT {
            return Err(FileCode::TooLarge.into());
        }
        publish(&file, &part, path, expected.is_some(), rules)
    };
    let saved = save();
    if saved.is_err() {
        let _ = fs::remove_file(&part);
    }
    saved?;
    Ok(FileReply::Saved { version: version(&fs::metadata(path)?) })
}

/// Arquivo incompleto, ao lado do definitivo para a troca ser só renomear.
fn part(target: &Path, upload: &str) -> Result<PathBuf, FileError> {
    if upload.len() != 32 || !upload.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(FileCode::InvalidPath.into());
    }
    Ok(target.with_file_name(format!(".proxhaven-{upload}.part")))
}

fn is_part(name: &str) -> bool {
    name.strip_prefix(".proxhaven-").is_some_and(|rest| rest.ends_with(".part"))
}

fn upload(
    target: &Path,
    part: &Path,
    (offset, size): (u64, u64),
    replace: bool,
    rules: &Rules,
    body: &mut dyn Read,
) -> Result<FileReply, FileError> {
    if offset == 0 {
        match fs::symlink_metadata(target) {
            Ok(found) if !found.is_file() => return Err(FileCode::IsFolder.into()),
            Ok(_) if !replace => return Err(FileCode::Exists.into()),
            _ => {}
        }
        let space = statvfs(target.parent().unwrap_or(target))?;
        if size > space.f_bavail * space.f_frsize {
            return Err(FileCode::NoSpace.into());
        }
    }
    let nofollow = OFlags::NOFOLLOW.bits() as i32;
    let mut file = OpenOptions::new()
        .write(true)
        .create(offset == 0)
        .truncate(false)
        .mode(0o600)
        .custom_flags(nofollow)
        .open(part)?;
    if file.metadata()?.len() < offset {
        return Err(FileCode::Changed.into());
    }
    // Uma parte repetida depois de uma queda substitui o que tinha chegado dela.
    file.set_len(offset)?;
    file.seek(SeekFrom::Start(offset))?;
    let limit = MAX_PART.min(size.saturating_sub(offset));
    let received = offset + io::copy(&mut body.take(limit + 1), &mut file)?;
    if received > offset + limit {
        let _ = fs::remove_file(part);
        return Err(FileCode::TooLarge.into());
    }
    let done = received == size;
    if done && let Err(error) = publish(&file, part, target, replace, rules) {
        let _ = fs::remove_file(part);
        return Err(error);
    }
    Ok(FileReply::Uploaded { received, done })
}

/// Grava de vez e troca. Um arquivo substituído passa o dono e as permissões ao novo e vai à lixeira.
fn publish(file: &File, part: &Path, target: &Path, replace: bool, rules: &Rules) -> Result<(), FileError> {
    file.sync_all()?;
    let old = match fs::symlink_metadata(target) {
        Ok(found) if !replace || !found.is_file() => return Err(FileCode::Exists.into()),
        Ok(found) => Some(found),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if let Some(old) = old {
        fchown(file, Some(old.uid()), Some(old.gid()))?;
        file.set_permissions(Permissions::from_mode(old.mode() & 0o7777))?;
        Trash(rules).keep(target)?;
        return Ok(fs::rename(part, target)?);
    }
    inherit_owner(file, target)?;
    file.set_permissions(Permissions::from_mode(0o644))?;
    rename_new(part, target)
}

/// Um arquivo novo é de quem é dono da pasta: numa pasta do servidor web, o servidor web o lê.
fn inherit_owner(file: &File, path: &Path) -> Result<(), FileError> {
    let parent = fs::metadata(path.parent().unwrap_or(path))?;
    let found = file.metadata()?;
    if (found.uid(), found.gid()) != (parent.uid(), parent.gid()) {
        fchown(file, Some(parent.uid()), Some(parent.gid()))?;
    }
    Ok(())
}

/// Renomeia sem nunca passar por cima de algo que exista.
pub(crate) fn rename_new(from: &Path, to: &Path) -> Result<(), FileError> {
    let flat = |p: &Path| p.file_name().map(OsStr::to_owned).is_some();
    if !flat(from) || !flat(to) {
        return Err(FileCode::InvalidPath.into());
    }
    Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
}

#[cfg(test)]
mod tests {
    use super::mounts;

    #[test]
    fn mounts_lists_only_real_disks() {
        let text = "/dev/loop0 / ext4 rw 0 0\nproc /proc proc rw 0 0\n/dev/sdb1 /mnt/meu\\040disco xfs rw 0 0\n\
                    nas:/a /mnt/nas nfs4 rw 0 0\noverlay /var/lib/docker/x overlay rw 0 0\n";
        let expected = [("/", "ext4"), ("/mnt/meu disco", "xfs")].map(|(p, k)| (p.to_owned(), k.to_owned()));
        assert_eq!(mounts(text), expected);
    }
}
