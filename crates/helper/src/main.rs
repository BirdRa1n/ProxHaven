use std::path::PathBuf;
use std::{env, fs};

use helper::Config;
use tracing_subscriber::EnvFilter;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).with_target(false).init();
    if let Err(error) = run().await {
        tracing::error!("{error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let var = |name: &str, default: &str| env::var(name).unwrap_or_else(|_| default.into());
    let user = var("PROXHAVEN_USER", "proxhaven");
    let config = Config {
        socket: var("PROXHAVEN_SOCKET", "/run/proxhaven/helper.sock").into(),
        allowed_uid: uid_of(&user).ok_or_else(|| format!("usuário {user} não existe"))?,
        pve_url: var("PROXHAVEN_PVE_URL", "https://127.0.0.1:8006").parse()?,
        certificates: var("PROXHAVEN_PVE_CERT", "/etc/pve/local/pveproxy-ssl.pem:/etc/pve/local/pve-ssl.pem")
            .split(':')
            .map(PathBuf::from)
            .collect(),
        legacy_db: var("PROXHAVEN_LEGACY_DB", "/opt/wg-proxy-manager/data.db").into(),
        nat_command: var("PROXHAVEN_NAT_COMMAND", "/usr/sbin/iptables-save -t nat")
            .split_whitespace()
            .map(Into::into)
            .collect(),
        work_dir: env::temp_dir(),
        state_dir: var("PROXHAVEN_STATE_DIR", "/var/lib/proxhaven-helper").into(),
        run_dir: var("PROXHAVEN_RUN_DIR", "/run/proxhaven-helper").into(),
        pve_dir: var("PROXHAVEN_PVE_DIR", "/etc/pve").into(),
        ssh: var("PROXHAVEN_SSH", "/usr/bin/ssh").into(),
    };
    let listener = helper::bind(&config)?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "proxhaven-helper pronto");
    helper::serve(listener, config).await?;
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
