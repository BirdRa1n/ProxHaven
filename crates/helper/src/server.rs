use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::Duration;
use std::{fs, io};

use protocol::{HelperError, MAX_REQUEST, Response, read_frame, write_frame};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::net::{Net, System};
use crate::{Config, ops};

const READ_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONNECTIONS: usize = 16;
/// Intervalo do trabalho periódico da área de rede.
const TICK: Duration = Duration::from_secs(30);

/// Cria o socket com acesso só para o dono e o grupo do serviço.
pub fn bind(config: &Config) -> io::Result<UnixListener> {
    match fs::remove_file(&config.socket) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&config.socket)?;
    fs::set_permissions(&config.socket, fs::Permissions::from_mode(0o660))?;
    Ok(listener)
}

pub async fn serve(listener: UnixListener, config: Config) -> io::Result<()> {
    let machines = Arc::new(System {
        ssh: config.ssh.clone(),
        runtime_dir: config.run_dir.join("ssh"),
        pve_dir: config.pve_dir.clone(),
    });
    let net = match Net::open(&config.state_dir, config.legacy_db.clone(), machines) {
        Ok(net) => Some(net.with_run_dir(config.run_dir.clone())),
        Err(error) => {
            // O resto do serviço continua; a área de rede responde com erro até o problema ser resolvido.
            tracing::error!(%error, "área de rede indisponível");
            None
        }
    };
    if let Some(net) = net.clone() {
        tokio::spawn(async move {
            let mut every = tokio::time::interval(TICK);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                every.tick().await;
                net.tick().await;
            }
        });
    }
    serve_with(listener, config, net).await
}

/// Como [`serve`], com a área de rede já aberta.
pub async fn serve_with(listener: UnixListener, config: Config, net: Option<Arc<Net>>) -> io::Result<()> {
    let config = Arc::new(config);
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let Ok(slot) = slots.clone().acquire_owned().await else {
            return Ok(());
        };
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(error) => {
                // Por exemplo, limite de arquivos abertos: espera em vez de girar em falso.
                tracing::warn!(%error, "falha ao aceitar conexão");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let (config, net) = (config.clone(), net.clone());
        tokio::spawn(async move {
            if let Err(error) = connection(stream, &config, net.as_ref()).await {
                tracing::debug!(%error, "conexão encerrada");
            }
            drop(slot);
        });
    }
}

async fn connection(mut stream: UnixStream, config: &Config, net: Option<&Arc<Net>>) -> io::Result<()> {
    let uid = stream.peer_cred()?.uid();
    if uid != config.allowed_uid {
        tracing::warn!(uid, "conexão recusada: usuário do sistema não autorizado");
        return Ok(());
    }
    let body = timeout(READ_TIMEOUT, read_frame(&mut stream, MAX_REQUEST)).await??;
    let response = match serde_json::from_slice(&body) {
        Ok(request) => ops::handle(request, config, net).await,
        Err(_) => Response::Error { code: HelperError::BadRequest },
    };
    timeout(WRITE_TIMEOUT, write_frame(&mut stream, &response)).await?
}
