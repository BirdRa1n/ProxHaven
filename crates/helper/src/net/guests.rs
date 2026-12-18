//! Tarefas dentro dos containers: instalar ou tirar o WireGuard e o `cloudflared`.
//!
//! Cada tarefa é uma pasta em `<run_dir>/tasks/<id>` com `params`, que a unidade
//! `proxhaven-guest-task@<id>` lê e apaga, e onde ela escreve `log` e `result`.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use ipnet::Ipv4Net;
use network::wg::{PeerConf, PrivateKey, add_peer, remove_peer};
use protocol::network::{GuestTask, NetErrorCode, PeerRole, TaskState, TaskView, TunnelPlace};
use pve_client::Secret;
use zeroize::Zeroizing;

use super::ports::subnet;
use super::{Net, Outcome, READ_LIMIT, Refusal};
use crate::run::{Script, TaskId};
use crate::store::{Peer, SecretOf, Tunnel, Vps};

/// Depois disso uma tarefa sem resultado conta como parada (a unidade tem limite de 15 minutos).
const TASK_LIMIT: Duration = Duration::from_secs(20 * 60);
/// Pastas de tarefas terminadas ficam um dia para consulta.
const KEEP_FOR: Duration = Duration::from_secs(24 * 3600);

fn failed(error: std::io::Error) -> Refusal {
    tracing::error!(%error, "falha na pasta de tarefas");
    Refusal::with(NetErrorCode::Failed, "task_dir")
}

impl Net {
    fn tasks_dir(&self) -> PathBuf {
        self.run_dir.join("tasks")
    }

    /// Apaga pastas antigas e diz se o container já tem uma tarefa rodando.
    fn sweep_tasks(&self, vmid: u32) -> Outcome<()> {
        let dir = self.tasks_dir();
        let Ok(entries) = fs::read_dir(&dir) else { return Ok(()) };
        let mut busy = false;
        for entry in entries.flatten() {
            let path = entry.path();
            let age =
                entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok());
            let age = age.unwrap_or_default();
            let done = path.join("result").exists();
            if (done && age > KEEP_FOR) || (!done && age > KEEP_FOR) {
                let _ = fs::remove_dir_all(&path);
                continue;
            }
            let same = fs::read_to_string(path.join("vmid")).is_ok_and(|v| v.trim() == vmid.to_string());
            if same && !done && age < TASK_LIMIT {
                busy = true;
            }
        }
        if busy { Err(Refusal::with(NetErrorCode::Busy, "guest_task")) } else { Ok(()) }
    }

    pub(super) async fn run_guest_task(&self, expected: u64, vmid: u32, task: GuestTask) -> Outcome<TaskView> {
        if !(100..=999_999_999).contains(&vmid) {
            return Err(Refusal::new(NetErrorCode::InvalidTarget));
        }
        self.sweep_tasks(vmid)?;
        let mut params = Zeroizing::new(String::new());
        let line = |params: &mut String, name: &str, value: &str| {
            params.push_str(name);
            params.push('=');
            params.push_str(value);
            params.push('\n');
        };
        line(&mut params, "VMID", &vmid.to_string());
        match task {
            GuestTask::InstallWireguard { vps } => {
                self.editable()?;
                line(&mut params, "TASK", "install_wireguard");
                self.guest_wireguard(expected, vmid, vps, &mut params, line).await?;
            }
            GuestTask::RemoveWireguard => {
                self.editable()?;
                line(&mut params, "TASK", "remove_wireguard");
                self.forget_guest_peers(expected, vmid).await?;
            }
            GuestTask::InstallCloudflared { tunnel, replace } => {
                line(&mut params, "TASK", "install_cloudflared");
                let stored =
                    self.store.read(|v| v.get::<Tunnel>(tunnel))?.ok_or(Refusal::new(NetErrorCode::NotFound))?;
                let token = match self.store.read(|v| v.secret(SecretOf::TunnelToken(tunnel)))? {
                    Some(token) => token,
                    None => {
                        let account = self.store.read(|v| v.get::<crate::store::Account>(stored.config.account))?;
                        let account = account.ok_or(Refusal::new(NetErrorCode::NotFound))?;
                        let token = self.cloudflare_for(&account)?.tunnel_token(&stored.config.tunnel).await?;
                        let revision = self.store.revision()?;
                        self.store.change(revision, |tx| tx.set_secret(SecretOf::TunnelToken(tunnel), &token))?;
                        token
                    }
                };
                line(&mut params, "CF_TOKEN", token.expose());
                line(&mut params, "CF_TUNNEL", &stored.config.tunnel);
                line(&mut params, "CF_REPLACE", if replace { "1" } else { "0" });
                let place = TunnelPlace::Guest { vmid };
                let revision = self.store.revision()?;
                self.store.change(revision, |tx| tx.update(tunnel, &Tunnel { place, ..stored.config.clone() }))?;
            }
            GuestTask::RemoveCloudflared => line(&mut params, "TASK", "remove_cloudflared"),
        }

        let id = TaskId::random().map_err(failed)?;
        let dir = self.tasks_dir().join(id.as_str());
        DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(failed)?;
        let write = |name: &str, text: &str| {
            let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(dir.join(name))?;
            file.write_all(text.as_bytes())
        };
        write("vmid", &vmid.to_string()).map_err(failed)?;
        write("params", &params).map_err(failed)?;
        if let Err(error) = self.machines.host().run(&Script::StartTask(id.clone()), READ_LIMIT).await {
            let _ = fs::remove_dir_all(&dir);
            return Err(error.into());
        }
        Ok(TaskView { id: id.as_str().to_owned(), vmid, state: TaskState::Running, log: Vec::new() })
    }

    /// Cria o participante na VPS antes de a tarefa rodar no container.
    async fn guest_wireguard(
        &self,
        expected: u64,
        vmid: u32,
        vps_id: i64,
        params: &mut String,
        line: impl Fn(&mut String, &str, &str),
    ) -> Outcome<()> {
        let vps = self.store.read(|v| v.get::<Vps>(vps_id))?.ok_or(Refusal::new(NetErrorCode::NotFound))?;
        let c = &vps.config;
        let not_ready = || Refusal::with(NetErrorCode::Failed, "vps_not_ready");
        let (Some(wg), Some(net), Some(key), Some(port)) = (c.wg.clone(), subnet(c), c.wg_key.clone(), c.wg_port)
        else {
            return Err(not_ready());
        };
        let server = c.address.as_deref().and_then(|a| a.parse::<Ipv4Net>().ok()).ok_or_else(not_ready)?;
        let peers = self.store.read(|v| v.list::<Peer>())?;
        let existing = peers.iter().find(|p| p.config.vps == vps_id && p.config.role == PeerRole::Guest { vmid });
        let runner = self.vps_runner(&vps)?;

        let (private, address, peer_id) = match existing {
            Some(p) => {
                let secret = self.store.read(|v| v.secret(SecretOf::PeerWireguard(p.id)))?;
                let private = secret.and_then(|s| PrivateKey::parse(s.expose())).ok_or_else(not_ready)?;
                let ip = p.config.address.split('/').next().and_then(|a| a.parse().ok()).ok_or_else(not_ready)?;
                (private, ip, Some(p.id))
            }
            None => {
                let state = Self::read_state(runner.as_ref()).await?;
                (PrivateKey::random(), self.free_peer_address(vps_id, &state, server)?, None)
            }
        };
        let conf = Zeroizing::new(runner.run(&Script::ReadWireguard(wg.clone()), READ_LIMIT).await?.stdout);
        let peer =
            PeerConf { key: private.public(), name: network::Name::try_from(format!("CT {vmid}")).ok(), address };
        let text = Secret::new(add_peer(&conf, &peer));
        runner.run(&Script::WriteWireguard { iface: wg, text }, super::APPLY_LIMIT).await?;

        if peer_id.is_none() {
            let stored = Peer {
                vps: vps_id,
                key: private.public(),
                name: peer.name.clone(),
                address: format!("{address}/32"),
                role: PeerRole::Guest { vmid },
            };
            self.store.change(expected, |tx| {
                let id = tx.add(None, &stored)?;
                tx.set_secret(SecretOf::PeerWireguard(id), &Secret::new(private.expose().as_str()))
            })?;
        }
        line(params, "WG_PRIVATE_KEY", private.expose().as_str());
        line(params, "WG_ADDRESS", &format!("{address}/{}", net.prefix_len()));
        line(params, "WG_PEER_KEY", key.as_str());
        line(params, "WG_ENDPOINT", &format!("{}:{port}", c.host));
        line(params, "WG_ALLOWED", &net.to_string());
        Ok(())
    }

    /// Tira o container de todas as VPS onde ele tinha túnel próprio.
    async fn forget_guest_peers(&self, expected: u64, vmid: u32) -> Outcome<()> {
        let peers = self.store.read(|v| v.list::<Peer>())?;
        let own: Vec<_> = peers.iter().filter(|p| p.config.role == PeerRole::Guest { vmid }).collect();
        for p in &own {
            let Some(vps) = self.store.read(|v| v.get::<Vps>(p.config.vps))? else { continue };
            let Some(wg) = vps.config.wg.clone() else { continue };
            let runner = self.vps_runner(&vps)?;
            let conf = Zeroizing::new(runner.run(&Script::ReadWireguard(wg.clone()), READ_LIMIT).await?.stdout);
            let text = Secret::new(remove_peer(&conf, &p.config.key));
            runner.run(&Script::WriteWireguard { iface: wg, text }, super::APPLY_LIMIT).await?;
        }
        if !own.is_empty() {
            self.store.change(expected, |tx| {
                for p in &own {
                    tx.remove::<Peer>(p.id)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    pub(super) fn show_task(&self, id: &str) -> Outcome<TaskView> {
        let id = TaskId::parse(id).ok_or(Refusal::new(NetErrorCode::NotFound))?;
        let dir = self.tasks_dir().join(id.as_str());
        let vmid = fs::read_to_string(dir.join("vmid")).map_err(|_| Refusal::new(NetErrorCode::NotFound))?;
        let vmid = vmid.trim().parse().map_err(|_| Refusal::new(NetErrorCode::NotFound))?;
        let log: Vec<String> =
            fs::read_to_string(dir.join("log")).unwrap_or_default().lines().map(Into::into).collect();
        let state = match fs::read_to_string(dir.join("result")).ok().as_deref().map(str::trim) {
            None => TaskState::Running,
            Some("ok") => TaskState::Done,
            Some(failure) => {
                let code = match failure.strip_prefix("failed ").unwrap_or("failed") {
                    "guest_stopped" => Some(NetErrorCode::GuestStopped),
                    "guest_unsupported" => Some(NetErrorCode::GuestUnsupported),
                    "other_tunnel" => Some(NetErrorCode::OtherTunnel),
                    _ => None,
                };
                if let Some(code) = code {
                    return Err(Refusal::new(code));
                }
                TaskState::Failed
            }
        };
        Ok(TaskView { id: id.as_str().to_owned(), vmid, state, log })
    }
}
