use network::Hostname;
use protocol::network::{DnsState, Grant};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::http::Call;
use crate::{CfError, Cloudflare};

/// Domínio administrado pela conta.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Zone {
    pub id: String,
    pub name: String,
    #[serde(default)]
    permissions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Record {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub proxied: bool,
}

impl Record {
    /// Registro que decide para onde o endereço vai; um TXT, por exemplo, não decide.
    fn routes(&self) -> bool {
        matches!(self.kind.as_str(), "A" | "AAAA" | "CNAME")
    }

    pub fn points_to(&self, tunnel: &str) -> bool {
        self.kind == "CNAME" && self.content.trim_end_matches('.').eq_ignore_ascii_case(&target(tunnel))
    }
}

fn target(tunnel: &str) -> String {
    format!("{tunnel}.cfargotunnel.com")
}

/// Situação do endereço em relação ao túnel, a partir dos registros dele.
///
/// Um CNAME para o túnel sem o proxy do Cloudflare não funciona, e conta como ausente.
pub(crate) fn state_of(records: &[&Record], tunnel: &str) -> DnsState {
    let elsewhere: Vec<_> = records.iter().filter(|r| !r.points_to(tunnel)).map(|r| r.content.as_str()).collect();
    if !elsewhere.is_empty() {
        DnsState::Elsewhere { to: elsewhere.join(", ") }
    } else if records.iter().any(|r| r.proxied) {
        DnsState::Ok
    } else {
        DnsState::Missing
    }
}

/// Zona de maior nome que contém o endereço.
pub(crate) fn zone_of<'a>(zones: &'a [Zone], host: &str) -> Option<&'a Zone> {
    let host = host.to_ascii_lowercase();
    let contains = |zone: &&Zone| {
        let name = zone.name.to_ascii_lowercase();
        host.strip_suffix(&name).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    zones.iter().filter(contains).max_by_key(|zone| zone.name.len())
}

impl Cloudflare {
    pub(crate) async fn can_edit_dns(&self) -> Result<bool, CfError> {
        let zones = self.zones().await?;
        let known = zones.iter().any(|z| z.permissions.iter().any(|p| p.starts_with("#dns_records:")));
        if known {
            return Ok(zones.iter().any(|z| z.permissions.iter().any(|p| p == "#dns_records:edit")));
        }
        let Some(zone) = zones.first() else {
            return Ok(false);
        };
        let path = ["zones", &zone.id, "dns_records"];
        self.send::<Vec<Record>>(Call { method: Method::GET, grant: Grant::Dns, path: &path, body: None }).await?;
        Ok(true)
    }

    /// Só as zonas desta conta: um túnel não atende domínios de outra.
    pub async fn zones(&self) -> Result<Vec<Zone>, CfError> {
        self.list(Grant::Dns, &["zones"], &[("account.id", &self.account)], 50).await
    }

    pub async fn zone(&self, host: &Hostname) -> Result<Zone, CfError> {
        let zones = self.zones().await?;
        if zones.is_empty() {
            // Sem permissão, a lista pode vir vazia em vez de ser recusada.
            return Err(CfError::Denied(Grant::Dns));
        }
        zone_of(&zones, host.as_str()).cloned().ok_or(CfError::ZoneNotFound)
    }

    /// Registros A, AAAA e CNAME do endereço.
    pub async fn records(&self, zone: &Zone, host: &Hostname) -> Result<Vec<Record>, CfError> {
        self.routing_records(zone, &[("name", &host.as_str().to_ascii_lowercase())]).await
    }

    pub(crate) async fn all_records(&self, zone: &Zone) -> Result<Vec<Record>, CfError> {
        self.routing_records(zone, &[]).await
    }

    async fn routing_records(&self, zone: &Zone, filter: &[(&str, &str)]) -> Result<Vec<Record>, CfError> {
        let path = ["zones", &zone.id, "dns_records"];
        let mut records: Vec<Record> = self.list(Grant::Dns, &path, filter, 1000).await?;
        records.retain(Record::routes);
        Ok(records)
    }

    pub async fn create_cname(&self, zone: &Zone, host: &Hostname, tunnel: &str) -> Result<(), CfError> {
        self.change_dns(Method::POST, zone, None, Some(cname(host, tunnel))).await
    }

    /// Troca os registros indicados pelo CNAME do túnel: ou tudo muda, ou nada.
    pub async fn replace_with_cname(
        &self,
        zone: &Zone,
        host: &Hostname,
        tunnel: &str,
        old: &[Record],
    ) -> Result<(), CfError> {
        let deletes: Vec<_> = old.iter().map(|record| json!({ "id": record.id })).collect();
        let body = json!({ "deletes": deletes, "posts": [cname(host, tunnel)] });
        self.change_dns(Method::POST, zone, Some("batch"), Some(body)).await
    }

    /// Liga o proxy do Cloudflare em um registro, sem mexer no resto dele.
    pub async fn enable_proxy(&self, zone: &Zone, record: &Record) -> Result<(), CfError> {
        self.change_dns(Method::PATCH, zone, Some(&record.id), Some(json!({ "proxied": true }))).await
    }

    pub async fn delete_record(&self, zone: &Zone, record: &Record) -> Result<(), CfError> {
        self.change_dns(Method::DELETE, zone, Some(&record.id), None).await
    }

    async fn change_dns(
        &self,
        method: Method,
        zone: &Zone,
        resource: Option<&str>,
        body: Option<Value>,
    ) -> Result<(), CfError> {
        let mut path = vec!["zones", &zone.id, "dns_records"];
        path.extend(resource);
        self.send::<Value>(Call { method, grant: Grant::Dns, path: &path, body }).await.map(drop)
    }
}

fn cname(host: &Hostname, tunnel: &str) -> Value {
    let name = host.as_str().to_ascii_lowercase();
    json!({ "type": "CNAME", "name": name, "content": target(tunnel), "proxied": true, "ttl": 1 })
}
