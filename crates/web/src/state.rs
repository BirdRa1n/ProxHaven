use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use protocol::tools::ToolsClient;
use protocol::{HelperClient, Request, Response};
use pve_client::{PveClient, PveError};
use tokio::sync::RwLock;

use crate::Config;
use crate::clock::Clock;
use crate::console::{Downloads, Grants};
use crate::db::Db;
use crate::limiter::Limiter;
use crate::session::Sessions;
use crate::tasks::Running;

/// Intervalos das consultas ao Proxmox.
#[derive(Debug, Clone)]
pub struct Timing {
    /// Atualização do painel, enquanto houver alguém olhando.
    pub poll: Duration,
    /// Maior espera entre tentativas quando o Proxmox não responde.
    pub retry_max: Duration,
    /// Acompanhamento de uma tarefa em andamento.
    pub task_poll: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self { poll: Duration::from_secs(5), retry_max: Duration::from_secs(60), task_poll: Duration::from_secs(1) }
    }
}

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

struct Inner {
    config: Config,
    timing: Timing,
    clock: Clock,
    helper: HelperClient,
    tools: ToolsClient,
    downloads: Downloads,
    pve: RwLock<Option<PveClient>>,
    sessions: Sessions,
    limiter: Limiter,
    db: Db,
    running: Running,
    consoles: Grants,
}

impl AppState {
    pub fn new(config: Config, timing: Timing) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        if config.trusted_proxies.is_empty() == config.client_ip_header.is_some() {
            return Err("trusted_proxies e client_ip_header só funcionam juntos".into());
        }
        let db = Db::open(&config.data_dir)?;
        Ok(Self(Arc::new(Inner {
            helper: HelperClient::new(config.helper_socket.clone()),
            tools: ToolsClient::new(config.tools_socket.clone()),
            downloads: Downloads::default(),
            config,
            timing,
            clock: Clock::default(),
            pve: RwLock::new(None),
            sessions: Sessions::default(),
            limiter: Limiter::default(),
            db,
            running: Running::default(),
            consoles: Grants::default(),
        })))
    }

    pub fn config(&self) -> &Config {
        &self.0.config
    }

    pub fn timing(&self) -> &Timing {
        &self.0.timing
    }

    pub fn clock(&self) -> &Clock {
        &self.0.clock
    }

    pub(crate) fn sessions(&self) -> &Sessions {
        &self.0.sessions
    }

    pub(crate) fn limiter(&self) -> &Limiter {
        &self.0.limiter
    }

    pub(crate) fn db(&self) -> &Db {
        &self.0.db
    }

    pub(crate) fn consoles(&self) -> &Grants {
        &self.0.consoles
    }

    pub(crate) fn running(&self) -> &Running {
        &self.0.running
    }

    pub(crate) fn helper(&self) -> &HelperClient {
        &self.0.helper
    }

    pub(crate) fn tools(&self) -> &ToolsClient {
        &self.0.tools
    }

    pub(crate) fn downloads(&self) -> &Downloads {
        &self.0.downloads
    }

    /// Executa uma chamada ao Proxmox. Se o certificado mudou, busca o novo e tenta mais uma vez.
    pub(crate) async fn call<T, F>(&self, run: impl Fn(PveClient) -> F) -> Result<T, PveError>
    where
        F: Future<Output = Result<T, PveError>>,
    {
        let current = self.0.pve.read().await.clone();
        let client = match current {
            Some(client) => client,
            None => self.connect().await?,
        };
        match run(client).await {
            Err(PveError::CertificateMismatch) => run(self.connect().await?).await,
            result => result,
        }
    }

    /// Pede o certificado ao serviço root, que é quem pode ler `/etc/pve`.
    async fn connect(&self) -> Result<PveClient, PveError> {
        let leaf_der = match self.0.helper.call(Request::ProxmoxCertificate).await {
            Ok(Response::Certificate { leaf_der }) => leaf_der,
            Ok(_) => {
                tracing::error!("o proxhaven-helper não informou o certificado do Proxmox");
                return Err(PveError::CertificateMismatch);
            }
            Err(error) => {
                tracing::error!(%error, "sem conexão com o proxhaven-helper");
                return Err(PveError::CertificateMismatch);
            }
        };
        let client = PveClient::new(self.0.config.pve_url.clone(), leaf_der)?;
        *self.0.pve.write().await = Some(client.clone());
        Ok(client)
    }
}
