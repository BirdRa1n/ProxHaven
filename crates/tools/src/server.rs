use std::os::unix::fs::{PermissionsExt, chown};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use std::{fs, io};

use files::worker::Scope;
use files::{FileError, FileOp, FileReply};
use protocol::tools::{Place, ToolCode, ToolOp, ToolReply, ToolsRequest, Usage};
use protocol::{MAX_REQUEST, MAX_RESPONSE, read_frame, write_frame};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::run::run;
use crate::update::{self, Updater};
use crate::{Config, Refusal, access, docker, hostnet, usage};

const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// Tempo parado que uma transferência aguenta.
const IDLE: Duration = Duration::from_secs(60);
const WORK: Duration = Duration::from_secs(85);
const QUICK: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 32;

/// Cria o socket com acesso só para o dono e o grupo do serviço.
pub fn bind(config: &Config) -> io::Result<UnixListener> {
    match fs::remove_file(&config.socket) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&config.socket)?;
    fs::set_permissions(&config.socket, fs::Permissions::from_mode(0o600))?;
    chown(&config.socket, Some(config.allowed_uid), None)?;
    Ok(listener)
}

pub async fn serve(listener: UnixListener, config: Config) -> io::Result<()> {
    let config = Arc::new(config);
    let pulls = docker::Pulls::default();
    let updater = Updater::default();
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let Ok(slot) = slots.clone().acquire_owned().await else {
            return Ok(());
        };
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(error) => {
                tracing::warn!(%error, "falha ao aceitar conexão");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let (config, pulls, updater) = (config.clone(), pulls.clone(), updater.clone());
        tokio::spawn(async move {
            if let Err(error) = connection(stream, &config, &pulls, &updater).await {
                tracing::debug!(%error, "conexão encerrada");
            }
            drop(slot);
        });
    }
}

async fn connection(
    mut stream: UnixStream,
    config: &Config,
    pulls: &docker::Pulls,
    updater: &Updater,
) -> io::Result<()> {
    let uid = stream.peer_cred()?.uid();
    if uid != config.allowed_uid {
        tracing::warn!(uid, "conexão recusada: usuário do sistema não autorizado");
        return Ok(());
    }
    let body = timeout(READ_TIMEOUT, read_frame(&mut stream, MAX_REQUEST)).await??;
    let (reply, content) = match handle(&body, &mut stream, config, pulls, updater).await {
        Ok(done) => done,
        Err(Refusal { code, detail }) => {
            if matches!(code, ToolCode::DockerFailed | ToolCode::NetFailed) {
                tracing::warn!(?code, detail, "o sistema recusou a operação");
            }
            (ToolReply::Refused { code, detail }, None)
        }
    };
    timeout(IDLE, write_frame(&mut stream, &reply)).await??;
    if let Some(mut content) = content {
        copy(&mut content.stdout, &mut stream).await?;
    }
    stream.shutdown().await?;
    // No Linux, fechar com conteúdo não lido faz a outra ponta receber um erro no lugar do fim da resposta.
    timeout(IDLE, tokio::io::copy(&mut stream, &mut tokio::io::sink())).await??;
    Ok(())
}

/// Conteúdo de um download. O processo morre se esta ponta for largada.
struct Content {
    stdout: ChildStdout,
    _child: Child,
}

async fn handle(
    body: &[u8],
    stream: &mut UnixStream,
    config: &Config,
    pulls: &docker::Pulls,
    updater: &Updater,
) -> Result<(ToolReply, Option<Content>), Refusal> {
    let request: ToolsRequest = serde_json::from_slice(body).map_err(|_| ToolCode::BadRequest)?;
    let user = request.auth.userid.clone();
    access::require(request.auth, &request.op, config).await?;
    let reply = match request.op {
        ToolOp::Files { place, op } => {
            if !op.is_read() {
                let (action, path) = op.describe();
                tracing::info!(user, ?place, action, path, "arquivos");
            }
            return work(scope(config, place).await?, &op, stream, config).await;
        }
        ToolOp::Docker { vmid, op } => {
            init_pid(config, vmid).await?;
            if !op.is_read() {
                let (action, target) = op.describe();
                tracing::info!(user, vmid, action, target, "docker");
            }
            ToolReply::Docker(docker::handle(config, pulls, vmid, op).await?)
        }
        ToolOp::Usage { place } => ToolReply::Usage(show_usage(config, place).await?),
        ToolOp::HostNet { op } => {
            tracing::info!(user, ?op, "rede do servidor");
            ToolReply::HostNet(hostnet::handle(config, op).await?)
        }
        ToolOp::Updates => ToolReply::Updates(update::show(config, updater).await?),
        ToolOp::Update { version } => {
            tracing::info!(user, version, "atualização do ProxHaven");
            ToolReply::Updates(update::start(config, updater, &version).await?)
        }
    };
    Ok((reply, None))
}

/// Processo inicial do container, que só existe se ele estiver ligado neste servidor.
async fn init_pid(config: &Config, vmid: u32) -> Result<u32, Refusal> {
    let output = run(config, "lxc-info", &["-n", &vmid.to_string(), "-p", "-H"], QUICK).await?;
    let pid = output.stdout.trim().parse().ok().filter(|pid| output.ok() && *pid > 1);
    pid.ok_or_else(|| ToolCode::GuestStopped.into())
}

async fn scope(config: &Config, place: Place) -> Result<Scope, Refusal> {
    match place {
        Place::Host => Ok(Scope::Host),
        Place::Guest(vmid) => Ok(Scope::Guest(init_pid(config, vmid).await?)),
    }
}

async fn show_usage(config: &Config, place: Place) -> Result<Usage, Refusal> {
    let scope = scope(config, place).await?;
    let (mut client, mut empty) = tokio::io::duplex(64);
    client.shutdown().await.map_err(|_| ToolCode::Internal)?;
    let show = ["ip", "-j", "-s", "address", "show"];
    let addresses = async {
        match scope {
            Scope::Host => run(config, show[0], &show[1..], QUICK).await,
            Scope::Guest(pid) => {
                let pid = pid.to_string();
                let mut args = vec!["--target", &pid, "--net", "--"];
                args.extend(show);
                run(config, "nsenter", &args, QUICK).await
            }
        }
    };
    let (disks, addresses) = tokio::join!(work(scope, &FileOp::Disks, &mut empty, config), addresses);
    let disks = match disks {
        Ok((ToolReply::Files(FileReply::Disks { disks }), _)) => disks,
        Ok(_) => return Err(ToolCode::Internal.into()),
        // Num container privilegiado ainda dá para mostrar a rede.
        Err(refusal) if refusal.code == ToolCode::Privileged => Vec::new(),
        Err(refusal) => return Err(refusal),
    };
    Ok(Usage { disks, interfaces: usage::interfaces(&addresses?.stdout) })
}

/// Roda a operação em um processo só dela, passando adiante o conteúdo que vier pela conexão.
async fn work(
    scope: Scope,
    op: &FileOp,
    input: &mut (impl AsyncRead + Unpin),
    config: &Config,
) -> Result<(ToolReply, Option<Content>), Refusal> {
    let internal = |error: io::Error| {
        tracing::error!(%error, "falha no processo de arquivos");
        Refusal::from(ToolCode::Internal)
    };
    let mut child = Command::new(&config.program)
        .arg("worker")
        .args(scope.args())
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .map_err(internal)?;
    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(ToolCode::Internal.into());
    };
    let send = async {
        write_frame(&mut stdin, op).await?;
        copy(input, &mut stdin).await?;
        drop(stdin);
        // A resposta é que encerra: um processo que recusou não lê o resto do conteúdo.
        std::future::pending::<io::Result<()>>().await
    };
    let frame = {
        let receive = async { timeout(WORK, read_frame(&mut stdout, MAX_RESPONSE)).await? };
        tokio::pin!(send, receive);
        tokio::select! {
            biased;
            frame = &mut receive => frame,
            _ = &mut send => receive.await,
        }
    };
    let frame = match frame {
        Ok(frame) => frame,
        // O processo termina com este código quando o container não é isolado do servidor.
        Err(e) if e.kind() == io::ErrorKind::TimedOut => return Err(internal(e)),
        Err(_) if child.wait().await.is_ok_and(|s| s.code() == Some(files::worker::PRIVILEGED)) => {
            return Err(ToolCode::Privileged.into());
        }
        Err(error) => return Err(internal(error)),
    };
    match serde_json::from_slice::<Result<FileReply, FileError>>(&frame).map_err(|e| internal(e.into()))? {
        Ok(reply) => {
            let content = matches!(reply, FileReply::Content { .. }).then_some(Content { stdout, _child: child });
            Ok((ToolReply::Files(reply), content))
        }
        Err(FileError { code, detail }) => Err(Refusal { code: ToolCode::File(code), detail }),
    }
}

/// Copia até o fim, desistindo se a transferência parar.
async fn copy(from: &mut (impl AsyncRead + Unpin), to: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let size = timeout(IDLE, from.read(&mut buffer)).await??;
        if size == 0 {
            return to.flush().await;
        }
        timeout(IDLE, to.write_all(&buffer[..size])).await??;
    }
}
