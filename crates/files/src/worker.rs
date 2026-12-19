//! Processo de uma operação só: recebe o pedido pela entrada padrão e responde pela saída.
//!
//! Nos dois sentidos vai um quadro (tamanho em `u32` big-endian e JSON) e, depois dele, o conteúdo
//! até o fim.

use std::io::{self, Read, Write};

use crate::{FileError, FileOp, FileReply, Rules, run};

const MAX_HEADER: usize = 64 * 1024;

/// Código de saída quando o container não é isolado do servidor.
pub const PRIVILEGED: i32 = 77;

/// Onde a operação acontece, pelos argumentos do processo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Host,
    /// Container, pelo processo inicial dele.
    Guest(u32),
}

impl Scope {
    pub fn parse(args: &[String]) -> Option<Self> {
        match args {
            [scope] if scope == "host" => Some(Self::Host),
            [scope, pid] if scope == "guest" => pid.parse().ok().map(Self::Guest),
            _ => None,
        }
    }

    pub fn args(self) -> Vec<String> {
        match self {
            Self::Host => vec!["host".into()],
            Self::Guest(pid) => vec!["guest".into(), pid.to_string()],
        }
    }
}

/// Entra no container, se for o caso, e atende um pedido. O processo não pode ter outras threads.
pub fn main(scope: Scope) -> io::Result<()> {
    let rules = match scope {
        Scope::Host => Rules::host(),
        Scope::Guest(pid) => {
            enter(pid)?;
            Rules::guest()
        }
    };
    serve(&rules, &mut io::stdin().lock(), &mut io::stdout().lock())
}

pub fn serve(rules: &Rules, input: &mut impl Read, output: &mut impl Write) -> io::Result<()> {
    let mut size = [0; 4];
    input.read_exact(&mut size)?;
    let size = u32::from_be_bytes(size) as usize;
    if size > MAX_HEADER {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut header = vec![0; size];
    input.read_exact(&mut header)?;
    let op: FileOp = serde_json::from_slice(&header)?;
    let (reply, content) = match run(op, rules, input) {
        Ok((reply, content)) => (Ok(reply), content),
        Err(error) => (Err(error), None),
    };
    let size = match &reply {
        Ok(FileReply::Content { size, .. }) => *size,
        _ => 0,
    };
    let reply: Result<FileReply, FileError> = reply;
    let body = serde_json::to_vec(&reply)?;
    output.write_all(&(body.len() as u32).to_be_bytes())?;
    output.write_all(&body)?;
    if let Some(content) = content {
        // Um arquivo que cresce enquanto é baixado não passa do tamanho anunciado.
        io::copy(&mut content.take(size), output)?;
    }
    output.flush()
}

/// Entra no container: direitos e arquivos passam a ser os dele.
///
/// Recusa um processo que esteja no mesmo espaço de usuários do servidor. Isso cobre containers
/// privilegiados e um número de processo reaproveitado.
#[cfg(target_os = "linux")]
fn enter(pid: u32) -> io::Result<()> {
    use std::fs::{File, read_link};
    use std::os::fd::AsFd;

    use rustix::process::{Gid, Uid};
    use rustix::thread::{
        LinkNameSpaceType, move_into_link_name_space, set_thread_groups, set_thread_res_gid, set_thread_res_uid,
    };

    let (users, mounts) = (format!("/proc/{pid}/ns/user"), format!("/proc/{pid}/ns/mnt"));
    if read_link(&users)? == read_link("/proc/self/ns/user")? {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "container privilegiado"));
    }
    let (users, mounts) = (File::open(users)?, File::open(mounts)?);
    move_into_link_name_space(users.as_fd(), Some(LinkNameSpaceType::User))?;
    move_into_link_name_space(mounts.as_fd(), Some(LinkNameSpaceType::Mount))?;
    set_thread_groups(&[])?;
    set_thread_res_gid(Gid::ROOT, Gid::ROOT, Gid::ROOT)?;
    set_thread_res_uid(Uid::ROOT, Uid::ROOT, Uid::ROOT)?;
    std::env::set_current_dir("/")
}

#[cfg(not(target_os = "linux"))]
fn enter(_pid: u32) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
