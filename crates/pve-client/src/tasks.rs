use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{GuestRef, PveClient, PveError, Ticket};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PowerAction {
    Start,
    Shutdown,
    Reboot,
    Stop,
}

impl PowerAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Shutdown => "shutdown",
            Self::Reboot => "reboot",
            Self::Stop => "stop",
        }
    }
}

/// Identificador de tarefa do Proxmox: `UPID:nó:pid:início:data:tipo:alvo:usuário:`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct Upid(String);

impl Upid {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn node(&self) -> &str {
        self.0.split(':').nth(1).unwrap_or_default()
    }
}

impl fmt::Display for Upid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("identificador de tarefa inválido")]
pub struct InvalidUpid;

impl FromStr for Upid {
    type Err = InvalidUpid;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = value.split(':').collect();
        let valid_text = value.len() <= 256 && value.bytes().all(|b| b.is_ascii_graphic() && b != b'/');
        let valid_node = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if valid_text && parts.len() == 9 && parts[0] == "UPID" && valid_node(parts[1]) {
            Ok(Self(value.to_owned()))
        } else {
            Err(InvalidUpid)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskStatus {
    pub running: bool,
    pub ok: Option<bool>,
    pub message: Option<String>,
}

impl PveClient {
    pub async fn power(&self, ticket: &Ticket, guest: &GuestRef, action: PowerAction) -> Result<Upid, PveError> {
        // Sem esta opção, forçar parada esperaria um desligamento travado terminar.
        let form: &[(&str, &str)] = if action == PowerAction::Stop { &[("overrule-shutdown", "1")] } else { &[] };
        let upid: String = self.post(Some(ticket), &guest.path(&["status", action.as_str()]), form).await?;
        upid.parse().map_err(|e: InvalidUpid| PveError::Api { status: 200, message: e.to_string() })
    }

    pub async fn task_status(&self, ticket: &Ticket, task: &Upid) -> Result<TaskStatus, PveError> {
        #[derive(Deserialize)]
        struct Raw {
            status: String,
            exitstatus: Option<String>,
        }
        let raw: Raw = self.get(Some(ticket), &["nodes", task.node(), "tasks", task.as_str(), "status"], &[]).await?;
        if raw.status == "running" {
            return Ok(TaskStatus { running: true, ok: None, message: None });
        }
        let exit = raw.exitstatus.unwrap_or_default();
        // Avisos não são falha: a operação foi concluída.
        let ok = exit == "OK" || exit.starts_with("WARNINGS");
        Ok(TaskStatus { running: false, ok: Some(ok), message: (!ok).then_some(exit) })
    }
}
