//! Docker dentro de um container, por `pct exec`.
//!
//! O que roda lá dentro é sempre um dos roteiros abaixo; nomes vão como argumentos, já conferidos.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use protocol::tools::{DockerContainer, DockerDisk, DockerImage, DockerOp, DockerReply, DockerStats, Pull, ToolCode};
use serde::Deserialize;

use crate::run::{Output, clean, run};
use crate::{Config, Refusal};

const QUICK: Duration = Duration::from_secs(40);
/// Parar um container espera ele terminar sozinho.
const SLOW: Duration = Duration::from_secs(80);
const PULL: Duration = Duration::from_secs(45 * 60);
const MISSING: i32 = 97;

/// Cada linha começa com a letra do que ela traz.
const SHOW: &str = r#"
command -v docker >/dev/null || exit 97
docker version --format 'V {{json .Server.Version}}' || exit 1
docker ps -a --no-trunc --format 'C {"id":{{json .ID}},"name":{{json .Names}},"image":{{json .Image}},"state":{{json .State}},"status":{{json .Status}},"ports":{{json .Ports}},"networks":{{json .Networks}},"project":{{json (.Label "com.docker.compose.project")}}}' || exit 1
docker images --no-trunc --format 'I {"id":{{json .ID}},"repository":{{json .Repository}},"tag":{{json .Tag}},"size":{{json .Size}},"created":{{json .CreatedSince}}}' || exit 1
ids=$(docker ps -aq --no-trunc)
[ -z "$ids" ] || docker inspect --type container --format 'U {{json .Image}}' $ids
timeout 20 docker system df --format 'D {"kind":{{json .Type}},"size":{{json .Size}},"reclaimable":{{json .Reclaimable}}}'
exit 0
"#;

const RUN: &str = r#"command -v docker >/dev/null || exit 97
exec docker "$@""#;

const LOGS: &str = r#"command -v docker >/dev/null || exit 97
exec docker logs --timestamps --tail 400 "$1" 2>&1"#;

const STATS: &str = r#"{"id":{{json .ID}},"cpu":{{json .CPUPerc}},"memory":{{json .MemUsage}},"share":{{json .MemPerc}},"network":{{json .NetIO}},"disk":{{json .BlockIO}}}"#;

#[derive(Debug, Clone, Default)]
pub struct Pulls(Arc<Mutex<HashMap<u32, Pull>>>);

fn container_id(id: &str) -> Result<&str, Refusal> {
    let ok = (12..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if ok { Ok(id) } else { Err(ToolCode::BadRequest.into()) }
}

/// Nome ou identificador de imagem. Não começa com `-`, para não virar opção.
fn image(name: &str) -> Result<&str, Refusal> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"._-/:@".contains(&b);
    let ok =
        name.len() <= 255 && name.bytes().all(plain) && name.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric());
    if ok { Ok(name) } else { Err(ToolCode::BadRequest.into()) }
}

async fn inside(config: &Config, vmid: u32, script: &str, args: &[&str], limit: Duration) -> Result<Output, Refusal> {
    let vmid = vmid.to_string();
    let mut all = vec!["exec", &vmid, "--", "sh", "-c", script, "proxhaven"];
    all.extend(args);
    let output = run(config, "pct", &all, limit).await?;
    match output.code {
        Some(0) => Ok(output),
        Some(MISSING) => Err(ToolCode::DockerMissing.into()),
        _ => Err(Refusal::with(ToolCode::DockerFailed, output.last_line())),
    }
}

async fn docker(config: &Config, vmid: u32, args: &[&str], limit: Duration) -> Result<Output, Refusal> {
    inside(config, vmid, RUN, args, limit).await
}

pub async fn handle(config: &Config, pulls: &Pulls, vmid: u32, op: DockerOp) -> Result<DockerReply, Refusal> {
    match op {
        DockerOp::Show => Ok(overview(&inside(config, vmid, SHOW, &[], QUICK).await?.stdout)),
        DockerOp::Stats => {
            let args = ["stats", "--no-stream", "--no-trunc", "--format", STATS];
            Ok(DockerReply::Stats { containers: stats(&docker(config, vmid, &args, QUICK).await?.stdout) })
        }
        DockerOp::Logs { id } => {
            let output = inside(config, vmid, LOGS, &[container_id(&id)?], QUICK).await?;
            let text = output.stdout.lines().map(clean).collect::<Vec<_>>().join("\n");
            Ok(DockerReply::Logs { text })
        }
        DockerOp::Start { id } => change(config, vmid, &["start", container_id(&id)?]).await,
        DockerOp::Stop { id } => change(config, vmid, &["stop", container_id(&id)?]).await,
        DockerOp::Restart { id } => change(config, vmid, &["restart", container_id(&id)?]).await,
        DockerOp::RemoveImage { id } => change(config, vmid, &["rmi", image(&id)?]).await,
        DockerOp::Prune => {
            let output = docker(config, vmid, &["image", "prune", "--all", "--force"], SLOW).await?;
            let freed =
                output.stdout.lines().find_map(|l| l.split_once("reclaimed space: ")).map(|(_, size)| clean(size));
            Ok(DockerReply::Pruned { freed: freed.unwrap_or_default() })
        }
        DockerOp::Pull { image: name } => {
            image(&name)?;
            pull(config.clone(), pulls.clone(), vmid, name)
        }
        DockerOp::Progress => {
            let pulls = pulls.0.lock().unwrap_or_else(|e| e.into_inner());
            Ok(DockerReply::Progress { pull: pulls.get(&vmid).cloned() })
        }
    }
}

async fn change(config: &Config, vmid: u32, args: &[&str]) -> Result<DockerReply, Refusal> {
    docker(config, vmid, args, SLOW).await.map(|_| DockerReply::Done)
}

/// O download continua depois da resposta. A página acompanha por `Progress`.
fn pull(config: Config, pulls: Pulls, vmid: u32, name: String) -> Result<DockerReply, Refusal> {
    let state = |running, ok, last| Pull { image: name.clone(), running, ok, last };
    {
        let mut all = pulls.0.lock().unwrap_or_else(|e| e.into_inner());
        if all.get(&vmid).is_some_and(|p| p.running) {
            return Err(ToolCode::DockerBusy.into());
        }
        all.insert(vmid, state(true, None, String::new()));
    }
    tokio::spawn(async move {
        let (ok, last) = match docker(&config, vmid, &["pull", &name], PULL).await {
            Ok(output) => (true, output.last_line()),
            Err(refusal) => (false, refusal.detail.unwrap_or_default()),
        };
        let done = Pull { image: name, running: false, ok: Some(ok), last };
        pulls.0.lock().unwrap_or_else(|e| e.into_inner()).insert(vmid, done);
    });
    Ok(DockerReply::Done)
}

#[derive(Deserialize)]
struct RawContainer {
    id: String,
    name: String,
    image: String,
    state: String,
    status: String,
    ports: String,
    networks: String,
    project: Option<String>,
}

#[derive(Deserialize)]
struct RawImage {
    id: String,
    repository: String,
    tag: String,
    size: String,
    created: String,
}

fn rows<'a, T: Deserialize<'a>>(text: &'a str, letter: char) -> impl Iterator<Item = T> {
    text.lines().filter_map(move |l| serde_json::from_str(l.strip_prefix(letter)?.strip_prefix(' ')?).ok())
}

pub fn overview(text: &str) -> DockerReply {
    let used: Vec<String> = rows(text, 'U').collect();
    let health = |status: &str| {
        let (_, inside) = status.rsplit_once('(')?;
        let word = inside.trim_end_matches(')').trim_start_matches("health: ");
        ["healthy", "unhealthy", "starting"].contains(&word).then(|| word.to_owned())
    };
    let containers = rows(text, 'C').map(|c: RawContainer| DockerContainer {
        health: health(&c.status),
        project: c.project.filter(|p| !p.is_empty()),
        id: c.id,
        name: c.name,
        image: c.image,
        state: c.state,
        status: c.status,
        ports: c.ports,
        networks: c.networks,
    });
    let images = rows(text, 'I').map(|i: RawImage| DockerImage {
        used_by: used.iter().filter(|u| **u == i.id).count() as u32,
        name: match (i.repository.as_str(), i.tag.as_str()) {
            ("<none>" | "", _) => None,
            (repository, "<none>" | "") => Some(repository.to_owned()),
            (repository, tag) => Some(format!("{repository}:{tag}")),
        },
        id: i.id,
        size: i.size,
        created: i.created,
    });
    DockerReply::Overview {
        version: rows(text, 'V').next().unwrap_or_default(),
        containers: containers.collect(),
        images: images.collect(),
        disk: rows::<DockerDisk>(text, 'D').collect(),
    }
}

#[derive(Deserialize)]
struct RawStats {
    id: String,
    cpu: String,
    memory: String,
    share: String,
    network: String,
    disk: String,
}

pub fn stats(text: &str) -> Vec<DockerStats> {
    let percent = |text: &str| text.trim_end_matches('%').parse().unwrap_or(0.0);
    let read = |line| serde_json::from_str::<RawStats>(line).ok();
    let row = |s: RawStats| DockerStats {
        cpu: percent(&s.cpu),
        memory_percent: percent(&s.share),
        id: s.id,
        memory: s.memory,
        network: s.network,
        disk: s.disk,
    };
    text.lines().filter_map(read).map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_become_options() {
        for bad in ["", "-f", "--all", "a b", "a;b", "$(x)", "a\nb", "ação"] {
            assert!(image(bad).is_err(), "{bad:?}");
            assert!(container_id(bad).is_err(), "{bad:?}");
        }
        for good in ["nginx", "ghcr.io/a/b:1.2", "registry:5000/a@sha256:00ff", "sha256:00ff"] {
            assert!(image(good).is_ok(), "{good:?}");
        }
        assert!(container_id("0123456789ab").is_ok() && container_id("0123456789AB").is_err());
    }
}
