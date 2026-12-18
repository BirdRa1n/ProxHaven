//! Onde os scripts rodam. Os testes trocam por máquinas simuladas.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use network::{Hostname, PortNumber, User};
use protocol::network::Reach;
use pve_client::Secret;

use crate::run::{Local, Runner, Ssh};

const REACH_TIMEOUT: Duration = Duration::from_secs(4);

/// Como entrar em uma VPS.
pub struct Access {
    pub host: Hostname,
    pub port: PortNumber,
    pub user: User,
    pub key: Secret,
    /// Identidade confirmada, como `tipo base64`.
    pub host_key: Option<String>,
}

pub type Probe<'a> = Pin<Box<dyn Future<Output = Reach> + Send + 'a>>;

pub trait Machines: Send + Sync {
    /// O próprio servidor Proxmox.
    fn host(&self) -> Arc<dyn Runner>;
    fn vps(&self, access: Access) -> Arc<dyn Runner>;
    /// Abre uma conexão TCP pela internet, como faria um visitante.
    fn reach<'a>(&'a self, host: &'a Hostname, port: PortNumber) -> Probe<'a>;
    /// Configuração do Proxmox de um container ou VM.
    fn guest_conf(&self, vmid: u32) -> Option<String>;
}

/// As máquinas de verdade.
pub struct System {
    pub ssh: PathBuf,
    /// Pasta privada para os arquivos temporários do SSH.
    pub runtime_dir: PathBuf,
    /// Normalmente `/etc/pve`.
    pub pve_dir: PathBuf,
}

impl Machines for System {
    fn host(&self) -> Arc<dyn Runner> {
        Arc::new(Local { shell: "/bin/bash".into() })
    }

    fn vps(&self, access: Access) -> Arc<dyn Runner> {
        Arc::new(Ssh {
            program: self.ssh.clone(),
            host: access.host,
            port: access.port,
            user: access.user,
            key: access.key,
            host_key: access.host_key,
            runtime_dir: self.runtime_dir.clone(),
        })
    }

    fn reach<'a>(&'a self, host: &'a Hostname, port: PortNumber) -> Probe<'a> {
        Box::pin(async move {
            let connect = tokio::net::TcpStream::connect((host.as_str(), port.get()));
            match tokio::time::timeout(REACH_TIMEOUT, connect).await {
                Ok(Ok(_)) => Reach::Open,
                _ => Reach::Closed,
            }
        })
    }

    fn guest_conf(&self, vmid: u32) -> Option<String> {
        ["lxc", "qemu-server"]
            .iter()
            .find_map(|kind| std::fs::read_to_string(self.pve_dir.join(kind).join(format!("{vmid}.conf"))).ok())
    }
}
