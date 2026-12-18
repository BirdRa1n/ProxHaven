use serde::{Deserialize, Serialize};

use crate::{GuestRef, PveClient, PveError, Ticket};

/// Um dia em intervalos de cinco minutos. O Proxmox 9 devolve um ponto por minuto.
const MAX_SAMPLES: usize = 288;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sample {
    pub time: i64,
    pub cpu: Option<f64>,
    pub mem: Option<f64>,
    pub net_in: Option<f64>,
    pub net_out: Option<f64>,
}

#[derive(Deserialize)]
struct Raw {
    time: i64,
    cpu: Option<f64>,
    /// `mem` nas máquinas, `memused` no servidor.
    #[serde(alias = "memused")]
    mem: Option<f64>,
    netin: Option<f64>,
    netout: Option<f64>,
}

impl PveClient {
    pub async fn guest_history(&self, ticket: &Ticket, guest: &GuestRef) -> Result<Vec<Sample>, PveError> {
        self.history(ticket, &guest.path(&["rrddata"])).await
    }

    pub async fn node_history(&self, ticket: &Ticket, node: &str) -> Result<Vec<Sample>, PveError> {
        self.history(ticket, &["nodes", node, "rrddata"]).await
    }

    async fn history(&self, ticket: &Ticket, path: &[impl AsRef<str>]) -> Result<Vec<Sample>, PveError> {
        let raw: Vec<Raw> = self.get(Some(ticket), path, &[("timeframe", "day"), ("cf", "AVERAGE")]).await?;
        let size = raw.len().div_ceil(MAX_SAMPLES).max(1);
        Ok(raw.chunks(size).map(summarize).collect())
    }
}

/// Média do intervalo. Sem nenhuma medida, o valor continua vazio: nunca vira zero.
fn summarize(chunk: &[Raw]) -> Sample {
    let mean = |field: fn(&Raw) -> Option<f64>| {
        let values: Vec<f64> = chunk.iter().filter_map(field).collect();
        (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
    };
    Sample {
        time: chunk[0].time,
        cpu: mean(|r| r.cpu),
        mem: mean(|r| r.mem),
        net_in: mean(|r| r.netin),
        net_out: mean(|r| r.netout),
    }
}
