use std::time::Duration;
use std::{env, fs, io};

use files::worker::{self, Scope};
use tools::{Config, hostnet, update};
use tracing_subscriber::EnvFilter;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    // Antes de tudo: entrar num container exige um processo com uma thread só.
    if let Some(("worker", scope)) = args.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        let Some(scope) = Scope::parse(scope) else { std::process::exit(2) };
        if let Err(error) = worker::main(scope) {
            eprintln!("arquivos: {error}");
            std::process::exit(if error.kind() == io::ErrorKind::PermissionDenied { worker::PRIVILEGED } else { 1 });
        }
        return;
    }
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).with_target(false).init();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
    let result = match runtime {
        Ok(runtime) => runtime.block_on(run(&args)),
        Err(error) => Err(error.into()),
    };
    if let Err(error) = result {
        tracing::error!("{error}");
        std::process::exit(1);
    }
}

async fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let var = |name: &str, default: &str| env::var(name).unwrap_or_else(|_| default.into());
    let config = |uid| -> Result<Config, Box<dyn std::error::Error>> {
        let socket = var("PROXHAVEN_SOCKET", "/run/proxhaven-tools/tools.sock").into();
        let url = var("PROXHAVEN_PVE_URL", "https://127.0.0.1:8006").parse()?;
        let mut config = Config::installed(socket, uid, url, env::current_exe()?);
        if let Ok(certificate) = env::var("PROXHAVEN_PVE_CERT") {
            config.certificates = vec![certificate.into()];
        }
        // Para os testes não dependerem do GitHub.
        if let Ok(releases) = env::var("PROXHAVEN_RELEASES_URL") {
            config.releases_url = releases.parse()?;
        }
        Ok(config)
    };
    let failed = |refusal: tools::Refusal| format!("{refusal:?}");
    match args {
        [] => {
            let user = var("PROXHAVEN_USER", "proxhaven");
            let config = config(uid_of(&user).ok_or_else(|| format!("usuário {user} não existe"))?)?;
            let listener = tools::bind(&config)?;
            tracing::info!(version = env!("CARGO_PKG_VERSION"), "proxhaven-tools pronto");
            tools::serve(listener, config).await?;
        }
        [command, id, seconds] if command == "undo" => {
            tokio::time::sleep(Duration::from_secs(seconds.parse()?)).await;
            if hostnet::undo(&config(0)?, id).await.map_err(failed)? {
                tracing::warn!("a mudança de rede não foi confirmada e voltou");
            }
        }
        [command] if command == "restore" => {
            if hostnet::restore_at_boot(&config(0)?).map_err(failed)? {
                tracing::warn!("uma mudança de rede não confirmada foi desfeita na partida");
            }
        }
        // Roda em uma unidade própria: a instalação para e reinicia este serviço.
        [command, version] if command == "update" => {
            if !update::install(&config(0)?, version).await.map_err(failed)? {
                return Err("a atualização falhou".into());
            }
            tracing::info!(version, "ProxHaven atualizado");
        }
        _ => return Err("uso: proxhaven-tools [undo ID SEGUNDOS | restore | update VERSÃO]".into()),
    }
    Ok(())
}

/// Aceita um número ou um nome de `/etc/passwd`.
fn uid_of(user: &str) -> Option<u32> {
    user.parse().ok().or_else(|| {
        let passwd = fs::read_to_string("/etc/passwd").ok()?;
        let line = passwd.lines().find(|l| l.split(':').next() == Some(user))?;
        line.split(':').nth(2)?.parse().ok()
    })
}
