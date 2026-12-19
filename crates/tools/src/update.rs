//! Atualização do próprio painel, a partir das versões publicadas no GitHub.
//!
//! O pedido só diz qual versão a pessoa viu. Endereço, nome do arquivo e conferência são decididos aqui:
//! só entra um pacote do repositório do projeto, mais novo que o instalado e com o resumo SHA-256 que o
//! GitHub calculou quando ele foi publicado.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use aws_lc_rs::digest::{Context, SHA256};
use protocol::tools::{Release, ToolCode, UpdateFailure, Updates};
use reqwest::redirect::Policy;
use rustls_platform_verifier::BuilderVerifierExt;
use serde::Deserialize;
use url::{Host, Url};

use crate::run::{clean, run};
use crate::{Config, Refusal};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const UNIT: &str = "proxhaven-update";

/// O GitHub aceita 60 consultas por hora de cada endereço.
const FRESH: Duration = Duration::from_secs(60 * 60);
const RETRY: Duration = Duration::from_secs(5 * 60);
const CHECK: Duration = Duration::from_secs(15);
const DOWNLOAD: Duration = Duration::from_secs(10 * 60);
const QUICK: Duration = Duration::from_secs(20);
const INSTALL: Duration = Duration::from_secs(20 * 60);

const MAX_LIST: usize = 4 * 1024 * 1024;
const MAX_PACKAGE: usize = 128 * 1024 * 1024;
const MAX_NOTES: usize = 20_000;
const MAX_RELEASES: usize = 20;

type Version = (u32, u32, u32);

/// Só `1.2.3`: versões de teste não são oferecidas, e nada além de números entra em nome de arquivo.
fn version(text: &str) -> Option<Version> {
    let mut parts = text.split('.').map(|part| {
        let plain =
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()) && (part == "0" || !part.starts_with('0'));
        plain.then(|| part.parse().ok()).flatten()
    });
    let found = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(found)
}

fn package(version: &str) -> String {
    format!("proxhaven_{version}-1_amd64.deb")
}

#[derive(Debug, Clone)]
struct Found {
    release: Release,
    /// SHA-256 do pacote, em hexadecimal.
    digest: String,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    body: Option<String>,
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    digest: Option<String>,
}

fn sha256(digest: &str) -> Option<String> {
    let hex = digest.strip_prefix("sha256:")?.to_ascii_lowercase();
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

/// Versões mais novas que `current`, da mais nova para a mais antiga. Sem pacote conferível, não aparece.
fn newer(list: Vec<RawRelease>, current: &str) -> Vec<Found> {
    let Some(current) = version(current) else { return Vec::new() };
    let mut found: Vec<(Version, Found)> = list
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let name = r.tag_name.strip_prefix('v')?.to_owned();
            let number = version(&name).filter(|v| *v > current)?;
            let asset = r.assets.iter().find(|a| a.name == package(&name))?;
            let digest = sha256(asset.digest.as_deref()?)?;
            let notes = r.body.unwrap_or_default().lines().map(clean).collect::<Vec<_>>().join("\n");
            let notes = notes.chars().take(MAX_NOTES).collect();
            let release = Release { version: name, notes, published: r.published_at.unwrap_or_default() };
            Some((number, Found { release, digest }))
        })
        .collect();
    found.sort_by_key(|(number, _)| std::cmp::Reverse(*number));
    found.dedup_by_key(|(number, _)| *number);
    found.into_iter().take(MAX_RELEASES).map(|(_, f)| f).collect()
}

/// `None` quando a consulta falhou.
type Checked = Option<(Instant, Option<Vec<Found>>)>;

#[derive(Debug, Clone, Default)]
pub struct Updater {
    checked: Arc<tokio::sync::Mutex<Checked>>,
    installing: Arc<Mutex<Option<String>>>,
}

impl Updater {
    fn installing(&self) -> MutexGuard<'_, Option<String>> {
        self.installing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn releases(&self, config: &Config, fresh: bool) -> Option<Vec<Found>> {
        let mut checked = self.checked.lock().await;
        if let Some((at, found)) = checked.as_ref().filter(|_| !fresh)
            && at.elapsed() < if found.is_some() { FRESH } else { RETRY }
        {
            return found.clone();
        }
        let found = check(config).await.inspect_err(|error| tracing::warn!(error, "sem resposta sobre versões novas"));
        let found = found.ok();
        *checked = Some((Instant::now(), found.clone()));
        found
    }
}

fn client(base: &Url, limit: Duration) -> Result<reqwest::Client, String> {
    let loopback = match base.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(|tls| tls.with_platform_verifier())
        .map_err(|e| e.to_string())?
        .with_no_client_auth();
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        // Vale também para os desvios. Sem https, só este próprio computador, nos testes.
        .https_only(!loopback)
        .redirect(Policy::limited(5))
        .timeout(limit)
        .user_agent(concat!("ProxHaven/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

/// Entrega a resposta em partes, sem passar de `limit` bytes.
async fn fetch(
    url: Url,
    time: Duration,
    limit: usize,
    mut part: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<(), String> {
    let reply = client(&url, time)?.get(url).send().await.and_then(reqwest::Response::error_for_status);
    let mut reply = reply.map_err(|e| e.to_string())?;
    let mut size = 0;
    while let Some(bytes) = reply.chunk().await.map_err(|e| e.to_string())? {
        size += bytes.len();
        if size > limit {
            return Err("resposta grande demais".into());
        }
        part(&bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

async fn check(config: &Config) -> Result<Vec<Found>, String> {
    let mut body = Vec::new();
    let keep = |bytes: &[u8]| {
        body.extend_from_slice(bytes);
        Ok(())
    };
    fetch(config.releases_url.clone(), CHECK, MAX_LIST, keep).await?;
    serde_json::from_slice(&body).map(|list| newer(list, CURRENT)).map_err(|e| e.to_string())
}

fn dir(config: &Config) -> PathBuf {
    config.state_dir.join("update")
}

fn failure_file(config: &Config) -> PathBuf {
    dir(config).join("failed.json")
}

fn failure(config: &Config) -> Option<UpdateFailure> {
    let failure: UpdateFailure = serde_json::from_slice(&fs::read(failure_file(config)).ok()?).ok()?;
    // Depois de atualizar por outro caminho, a falha antiga não interessa mais.
    (version(&failure.version)? > version(CURRENT)?).then_some(failure)
}

/// Fica em arquivo porque o serviço pode reiniciar no meio da instalação.
fn fail(config: &Config, version: &str, detail: &str) {
    tracing::error!(version, detail, "a atualização falhou");
    let failure = UpdateFailure { version: version.into(), detail: detail.into() };
    let saved = serde_json::to_vec(&failure).map_err(io::Error::from).and_then(|f| fs::write(failure_file(config), f));
    if let Err(error) = saved {
        tracing::error!(%error, "não foi possível guardar a falha");
    }
}

pub async fn show(config: &Config, updater: &Updater) -> Result<Updates, Refusal> {
    let failed = failure(config);
    let installing = {
        let mut installing = updater.installing();
        // A instalação roda em outro processo, que avisa da falha pelo arquivo.
        if failed.is_some() {
            *installing = None;
        }
        installing.clone()
    };
    // Durante a instalação basta o andamento.
    let found = match &installing {
        Some(_) => updater.checked.lock().await.as_ref().and_then(|(_, found)| found.clone()).unwrap_or_default(),
        None => updater.releases(config, false).await.ok_or(ToolCode::UpdateOffline)?,
    };
    let releases = found.into_iter().map(|f| f.release).collect();
    Ok(Updates { current: CURRENT.into(), releases, installing, failed })
}

/// Começa a atualização e responde logo. A página acompanha por [`show`].
pub async fn start(config: &Config, updater: &Updater, wanted: &str) -> Result<Updates, Refusal> {
    // Reiniciar os serviços no meio de um teste de rede confundiria a confirmação.
    if config.state_dir.join("network/pending.json").exists() {
        return Err(ToolCode::NetPending.into());
    }
    let busy = |installing: &Option<String>| installing.is_some() && failure(config).is_none();
    if busy(&updater.installing()) {
        return Err(ToolCode::UpdateBusy.into());
    }
    let found = updater.releases(config, true).await.ok_or(ToolCode::UpdateOffline)?;
    let newest = found.into_iter().next().filter(|f| f.release.version == wanted).ok_or(ToolCode::UpdateChanged)?;
    {
        let mut installing = updater.installing();
        // Outro pedido pode ter começado durante a consulta.
        if busy(&installing) {
            return Err(ToolCode::UpdateBusy.into());
        }
        let cleared = fs::remove_file(failure_file(config));
        if cleared.is_err_and(|e| e.kind() != io::ErrorKind::NotFound) {
            return Err(ToolCode::Internal.into());
        }
        *installing = Some(newest.release.version.clone());
    }
    let (task, updates) = (config.clone(), updater.clone());
    tokio::spawn(async move {
        if let Err(detail) = prepare(&task, &newest).await {
            fail(&task, &newest.release.version, &detail);
            *updates.installing() = None;
        }
    });
    show(config, updater).await
}

/// Baixa, confere e entrega a instalação a uma unidade à parte.
async fn prepare(config: &Config, found: &Found) -> Result<(), String> {
    let name = package(&found.release.version);
    let dir = dir(config);
    DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(&name);
    let _ = fs::remove_file(&path);
    let mut file =
        OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).map_err(|e| e.to_string())?;
    let url = config.downloads_url.join(&format!("v{}/{name}", found.release.version)).map_err(|e| e.to_string())?;
    let mut digest = Context::new(&SHA256);
    let save = |bytes: &[u8]| {
        digest.update(bytes);
        file.write_all(bytes)
    };
    let downloaded =
        fetch(url, DOWNLOAD, MAX_PACKAGE, save).await.and_then(|()| file.sync_all().map_err(|e| e.to_string()));
    let hex: String = digest.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
    let checked = match downloaded {
        Ok(()) if hex != found.digest => Err("sha256".into()),
        Ok(()) => identity(config, &path.to_string_lossy(), &found.release.version).await,
        Err(error) => Err(error),
    };
    if let Err(error) = checked {
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    let (unit, program) = (format!("--unit={UNIT}"), config.program.to_string_lossy());
    let args = ["--quiet", "--collect", &unit, &program, "update", &found.release.version];
    let started = run(config, "systemd-run", &args, QUICK).await.map_err(|r| r.detail.unwrap_or_default())?;
    if started.ok() { Ok(()) } else { Err(started.last_line()) }
}

/// O conteúdo do pacote precisa ser o que o nome diz.
async fn identity(config: &Config, path: &str, version: &str) -> Result<(), String> {
    let args = ["--show", "--showformat=${Package} ${Version} ${Architecture}", path];
    let output = run(config, "dpkg-deb", &args, QUICK).await.map_err(|r| r.detail.unwrap_or_default())?;
    if !output.ok() {
        return Err(output.last_line());
    }
    if output.stdout.trim() == format!("proxhaven {version}-1 amd64") { Ok(()) } else { Err("package".into()) }
}

/// Roda na unidade à parte, com o pacote já conferido. Devolve `false` se o apt recusou.
pub async fn install(config: &Config, wanted: &str) -> Result<bool, Refusal> {
    version(wanted).ok_or(ToolCode::BadRequest)?;
    let path = dir(config).join(package(wanted));
    let file = path.to_string_lossy();
    let args = [
        "DEBIAN_FRONTEND=noninteractive",
        // Quem decide o que reiniciar é o próprio pacote.
        "NEEDRESTART_SUSPEND=1",
        "apt-get",
        "install",
        "--yes",
        "--option=DPkg::Lock::Timeout=300",
        &file,
    ];
    let result = run(config, "env", &args, INSTALL).await;
    let _ = fs::remove_file(&path);
    let detail = match result {
        Ok(output) if output.ok() => return Ok(true),
        Ok(output) => output.last_line(),
        Err(refusal) => refusal.detail.unwrap_or_default(),
    };
    fail(config, wanted, &detail);
    Ok(false)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn release(tag: &str, change: impl FnOnce(&mut serde_json::Value)) -> RawRelease {
        let name = package(tag.trim_start_matches('v'));
        let digest = format!("sha256:{}", "a".repeat(64));
        let mut value = json!({ "tag_name": tag, "body": "x", "assets": [{ "name": name, "digest": digest }] });
        change(&mut value);
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn versions_are_three_plain_numbers() {
        assert_eq!(version("1.20.3"), Some((1, 20, 3)));
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.3-rc1", "01.2.3", "+1.2.3", "1.2.x", "../1.2.3", "1.2.99999999999"]
        {
            assert_eq!(version(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_newer_releases_with_a_checkable_package_are_offered() {
        let list = vec![
            release("v1.0.0", |_| {}),
            release("v1.2.0", |_| {}),
            release("v1.10.0", |_| {}),
            release("v1.11.0", |r| r["draft"] = true.into()),
            release("v1.12.0", |r| r["prerelease"] = true.into()),
            release("v1.13.0", |r| r["assets"] = json!([])),
            release("v1.14.0", |r| r["assets"][0]["digest"] = serde_json::Value::Null),
            release("v1.15.0", |r| r["assets"][0]["digest"] = "sha256:../../x".into()),
            release("1.16.0", |_| {}),
        ];
        let versions: Vec<String> = newer(list, "1.0.0").into_iter().map(|f| f.release.version).collect();
        assert_eq!(versions, ["1.10.0", "1.2.0"], "a ordem é numérica, e não alfabética");
    }
}
