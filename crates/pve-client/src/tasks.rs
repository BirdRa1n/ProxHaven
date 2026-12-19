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

/// Tarefa recente de um nó, como o Proxmox lista.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskEntry {
    pub id: Upid,
    /// Tipo do Proxmox, como `vzdump` ou `qmstart`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Alvo, em geral o número da máquina. Vazio em tarefas do nó.
    pub target: Option<String>,
    pub user: String,
    /// Segundos desde 1970.
    pub start: i64,
    pub end: Option<i64>,
    pub running: bool,
    pub ok: Option<bool>,
    pub message: Option<String>,
}

/// Linha do registro de uma tarefa. `n` começa em 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    pub n: u32,
    pub t: String,
}

/// Avisos não são falha: a operação foi concluída.
fn finished(exit: String) -> (Option<bool>, Option<String>) {
    let ok = exit == "OK" || exit.starts_with("WARNINGS");
    (Some(ok), (!ok).then_some(exit))
}

impl PveClient {
    /// As tarefas mais recentes do nó, em andamento e concluídas, que o usuário pode ver.
    pub async fn node_tasks(&self, ticket: &Ticket, node: &str, limit: u32) -> Result<Vec<TaskEntry>, PveError> {
        #[derive(Deserialize)]
        struct Raw {
            upid: String,
            #[serde(rename = "type")]
            kind: String,
            id: Option<String>,
            user: String,
            starttime: i64,
            endtime: Option<i64>,
            status: Option<String>,
        }
        let limit = limit.to_string();
        let query = [("source", "all"), ("limit", limit.as_str())];
        let raw: Vec<Raw> = self.get(Some(ticket), &["nodes", node, "tasks"], &query).await?;
        let mut tasks: Vec<TaskEntry> = raw
            .into_iter()
            // Uma linha que não é tarefa não tem como ser aberta depois.
            .filter_map(|r| {
                let id = r.upid.parse().ok()?;
                let running = r.status.is_none() || r.status.as_deref() == Some("running");
                let (ok, message) = if running { (None, None) } else { finished(r.status.unwrap_or_default()) };
                let target = r.id.filter(|id| !id.is_empty());
                Some(TaskEntry {
                    id,
                    kind: r.kind,
                    target,
                    user: r.user,
                    start: r.starttime,
                    end: r.endtime,
                    running,
                    ok,
                    message,
                })
            })
            .collect();
        tasks.sort_by_key(|task| std::cmp::Reverse(task.start));
        Ok(tasks)
    }

    /// Linhas do registro a partir de `start` (contando de zero).
    pub async fn task_log(
        &self,
        ticket: &Ticket,
        task: &Upid,
        start: u32,
        limit: u32,
    ) -> Result<Vec<LogLine>, PveError> {
        let (start, limit) = (start.to_string(), limit.to_string());
        let query = [("start", start.as_str()), ("limit", limit.as_str())];
        self.get(Some(ticket), &["nodes", task.node(), "tasks", task.as_str(), "log"], &query).await
    }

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
        let (ok, message) = finished(raw.exitstatus.unwrap_or_default());
        Ok(TaskStatus { running: false, ok, message })
    }
}
