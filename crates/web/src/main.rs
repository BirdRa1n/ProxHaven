use std::error::Error;
use std::net::TcpListener;
use std::{env, fs, io};

use tracing_subscriber::EnvFilter;
use web::{AppState, Config, Limits, Timing, router, tls};

const DEFAULT_CONFIG: &str = "/etc/proxhaven/config.toml";

#[tokio::main]
async fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).with_target(false).init();
    if let Err(error) = run().await {
        tracing::error!("{error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn Error + Send + Sync>> {
    let path = env::var("PROXHAVEN_CONFIG").unwrap_or_else(|_| DEFAULT_CONFIG.into());
    let config: Config = match fs::read_to_string(&path) {
        Ok(text) => text.parse().map_err(|e| format!("{path}: {e}"))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Config::default(),
        Err(e) => return Err(format!("{path}: {e}").into()),
    };
    let (cert, key) = tls::load_or_create(&config)?;
    let tls = tls::server_config(&cert, &key).map_err(|e| format!("certificado HTTPS inválido: {e}"))?;
    let listen = config.listen;
    let app = router(AppState::new(config, Timing::default())?);

    let listener = TcpListener::bind(listen).map_err(|e| format!("não foi possível atender em {listen}: {e}"))?;
    listener.set_nonblocking(true)?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "ProxHaven em https://{listen}");
    web::serve(listener, tls, app, Limits::default()).await?;
    Ok(())
}
