use std::collections::HashMap;

use network::Hostname;
use protocol::network::{DnsState, RouteView, Service};

use crate::dns::{state_of, zone_of};
use crate::ingress::parse_service;
use crate::{CfError, Cloudflare, Ingress, Record, Zone};

/// O túnel já está como pedido; aqui está o que aconteceu com o DNS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteChange {
    /// Situação do registro depois da mudança.
    pub dns: DnsState,
    /// Por que o DNS não mudou. Repetir a operação é seguro e tenta só o que falta.
    pub dns_error: Option<CfError>,
}

impl RouteChange {
    /// Junta a situação anterior com o resultado da tentativa de mudança.
    fn after(result: Result<(), CfError>, before: DnsState, done: DnsState) -> Self {
        match result {
            Ok(()) => Self { dns: done, dns_error: None },
            // Sem resposta, a mudança pode ou não ter sido feita.
            Err(CfError::Unreachable) => Self { dns: DnsState::Unknown, dns_error: Some(CfError::Unreachable) },
            Err(error) => Self { dns: before, dns_error: Some(error) },
        }
    }

    fn unknown(error: CfError) -> Self {
        Self { dns: DnsState::Unknown, dns_error: Some(error) }
    }
}

impl Cloudflare {
    /// Cria ou altera um endereço público e o registro DNS dele.
    ///
    /// Um erro significa que o DNS não foi tocado. Se o endereço aponta para outro lugar, devolve
    /// [`CfError::DnsElsewhere`] antes de alterar qualquer coisa, a menos que `replace_dns` confirme.
    pub async fn save_route(
        &self,
        tunnel: &str,
        host: &Hostname,
        service: &Service,
        replace_dns: bool,
    ) -> Result<RouteChange, CfError> {
        let mut ingress = self.editable_ingress(tunnel).await?;
        let dns = match self.lookup(host).await {
            Ok(dns) => Ok(dns),
            // Sem acesso ao DNS, o túnel ainda pode ser configurado.
            Err(error @ (CfError::Denied(_) | CfError::ZoneNotFound)) => Err(error),
            Err(error) => return Err(error),
        };
        if let Ok((_, records)) = &dns
            && let DnsState::Elsewhere { to } = state(records, tunnel)
            && !replace_dns
        {
            return Err(CfError::DnsElsewhere { to });
        }
        if ingress.set(host, service) {
            self.put_ingress(tunnel, &ingress).await?;
        }

        let (zone, records) = match dns {
            Ok(dns) => dns,
            Err(error) => return Ok(RouteChange::unknown(error)),
        };
        let before = state(&records, tunnel);
        let result = match (&before, records.first()) {
            (DnsState::Ok, _) => Ok(()),
            (DnsState::Missing, Some(record)) => self.enable_proxy(&zone, record).await,
            (_, None) => self.create_cname(&zone, host, tunnel).await,
            _ => self.replace_with_cname(&zone, host, tunnel, &records).await,
        };
        Ok(RouteChange::after(result, before, DnsState::Ok))
    }

    /// Tira o endereço do túnel e apaga o registro DNS, se ele ainda apontar para o túnel.
    pub async fn remove_route(&self, tunnel: &str, host: &Hostname) -> Result<RouteChange, CfError> {
        let mut ingress = self.editable_ingress(tunnel).await?;
        if ingress.remove(host) {
            self.put_ingress(tunnel, &ingress).await?;
        }
        let (zone, records) = match self.lookup(host).await {
            Ok(dns) => dns,
            Err(error) => return Ok(RouteChange::unknown(error)),
        };
        let before = state(&records, tunnel);
        // Entradas limitadas a um caminho continuam no túnel e precisam do registro.
        let in_use = ingress.entries().iter().any(|e| e.host.eq_ignore_ascii_case(host.as_str()));
        let ours = records.iter().find(|r| r.points_to(tunnel)).filter(|_| !in_use);
        let Some(record) = ours else {
            return Ok(RouteChange { dns: before, dns_error: None });
        };
        let result = self.delete_record(&zone, record).await;
        Ok(RouteChange::after(result, before, DnsState::Missing))
    }

    /// Endereços do túnel como estão no Cloudflare. `known` são os cadastrados no painel.
    ///
    /// Sem acesso ao DNS, a lista vem mesmo assim, com [`DnsState::Unknown`].
    pub async fn route_views(&self, tunnel: &str, known: &[Hostname]) -> Result<Vec<RouteView>, CfError> {
        let entries = self.ingress(tunnel).await?.entries();
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let zones = self.zones().await.unwrap_or_default();
        // Uma leitura por zona em vez de uma por endereço.
        let mut by_zone: HashMap<&str, Option<Vec<Record>>> = HashMap::new();
        let mut views = Vec::with_capacity(entries.len());
        for entry in entries {
            let mut dns = DnsState::Unknown;
            if let Some(zone) = zone_of(&zones, &entry.host) {
                if !by_zone.contains_key(zone.id.as_str()) {
                    by_zone.insert(&zone.id, self.all_records(zone).await.ok());
                }
                if let Some(Some(records)) = by_zone.get(zone.id.as_str()) {
                    let same: Vec<_> = records.iter().filter(|r| r.name.eq_ignore_ascii_case(&entry.host)).collect();
                    dns = state_of(&same, tunnel);
                }
            }
            let in_panel = known.iter().any(|host| host.as_str().eq_ignore_ascii_case(&entry.host));
            views.push(RouteView {
                // O painel só cria entradas para o endereço inteiro.
                outside: !in_panel || entry.path.is_some(),
                editable: parse_service(&entry.service).filter(|_| entry.path.is_none()),
                host: match entry.path {
                    Some(path) => format!("{}/{}", entry.host, path.trim_start_matches('/')),
                    None => entry.host,
                },
                service: entry.service,
                dns,
                shadowed: entry.shadowed,
            });
        }
        Ok(views)
    }

    async fn editable_ingress(&self, tunnel: &str) -> Result<Ingress, CfError> {
        if !self.tunnel(tunnel).await?.remote {
            return Err(CfError::LocalConfig);
        }
        self.ingress(tunnel).await
    }

    async fn lookup(&self, host: &Hostname) -> Result<(Zone, Vec<Record>), CfError> {
        let zone = self.zone(host).await?;
        let records = self.records(&zone, host).await?;
        Ok((zone, records))
    }
}

fn state(records: &[Record], tunnel: &str) -> DnsState {
    state_of(&records.iter().collect::<Vec<_>>(), tunnel)
}
