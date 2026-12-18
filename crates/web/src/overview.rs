//! Dados da tela inicial, montados com a permissão de cada usuário.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::StreamExt;
use futures_util::stream;
use legacy::{KnownGuest, LegacyData, MigrationReport, Proto};
use protocol::network::{NetIssue, NetOp, NetReply, NetworkRequest, NetworkView, Stage, Target, TunnelPlace};
use protocol::{HelperError, Request, Response, TicketWire};
use pve_client::{Guest, GuestDetail, GuestRef, Node, PveError, Storage, Ticket};
use serde::Serialize;

use crate::{ApiError, AppState, CurrentUser};

/// Configuração, endereço e acesso externo mudam pouco; são relidos a cada minuto.
const SLOW_TTL: Duration = Duration::from_secs(60);
/// Logo depois de ligar, a máquina ainda não tem endereço.
const MISSING_IP_TTL: Duration = Duration::from_secs(10);
/// Avisos da área de rede precisam chegar logo.
const NETWORK_TTL: Duration = Duration::from_secs(15);
const PARALLEL_DETAILS: usize = 6;
const DISK_ALERT_PERCENT: u128 = 80;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Overview {
    pub nodes: Vec<Node>,
    pub guests: Vec<GuestRow>,
    pub storages: Vec<Storage>,
    pub alerts: Vec<Alert>,
    /// `None` sem permissão de administrador, ou sem nada configurado. Vem do WG Manager até a troca.
    pub external: Option<External>,
    /// Momento da leitura, em milissegundos.
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GuestRow {
    #[serde(flatten)]
    pub guest: Guest,
    pub ip: Option<String>,
    pub onboot: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Alert {
    pub code: &'static str,
    pub subject: String,
    pub value: Option<f64>,
    pub guest: Option<GuestRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct External {
    pub rules: Vec<ExternalRule>,
    pub routes: Vec<ExternalRoute>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExternalRule {
    pub port: u16,
    pub protocols: Vec<Proto>,
    pub server: Option<String>,
    pub target: Option<String>,
    pub target_port: Option<u16>,
    pub description: Option<String>,
    pub enabled: bool,
    pub vmid: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExternalRoute {
    pub url: String,
    pub service: String,
    pub tunnel: String,
    pub vmid: Option<u32>,
}

/// Leituras lentas de uma sessão. Nunca é compartilhado entre contas.
#[derive(Default)]
pub struct Cache {
    details: HashMap<GuestRef, (Instant, bool, GuestDetail)>,
    legacy: Option<(Instant, Option<Arc<LegacyData>>)>,
    network: Option<(Instant, Option<Arc<NetworkView>>)>,
}

pub async fn load(state: &AppState, user: &CurrentUser) -> Result<Overview, ApiError> {
    let ticket = &user.ticket(state).await?;
    let (nodes, guests, storages) = state.call(|pve| async move { pve.resources(ticket).await }).await?;
    let mut cache = user.session.cache.lock().await;
    let guests = with_details(state, ticket, guests, &mut cache).await;
    // Depois da troca, o WG Manager não diz mais nada sobre o acesso externo.
    let network = cached_network(state, ticket, &mut cache).await.filter(|view| in_charge(view));
    let legacy = match network {
        Some(_) => None,
        None => cached_legacy(state, ticket, &mut cache).await,
    };
    drop(cache);

    let mut alerts = guest_alerts(&guests);
    alerts.extend(storage_alerts(&storages));
    if let Some(view) = &network {
        alerts.extend(network_alerts(view));
    }
    let external = network.map(|view| external_of(&view)).or_else(|| {
        legacy.map(|data| {
            let issues = legacy::report(&data, &known_guests(&guests)).issues.len();
            if issues > 0 {
                let value = Some(issues as f64);
                alerts.push(Alert { code: "migration.issues", subject: "WG Manager".into(), value, guest: None });
            }
            external(&data, &guests)
        })
    });
    Ok(Overview { nodes, guests, storages, alerts, external, at: now_millis() })
}

pub fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

/// Relatório da migração, sempre com dados recém-lidos.
pub async fn migration(state: &AppState, user: &CurrentUser) -> Result<MigrationReport, ApiError> {
    let ticket = &user.ticket(state).await?;
    let data = read_legacy(state, ticket).await?;
    let (_, guests, _) = state.call(|pve| async move { pve.resources(ticket).await }).await?;
    let mut cache = user.session.cache.lock().await;
    let guests = with_details(state, ticket, guests, &mut cache).await;
    Ok(legacy::report(&data, &known_guests(&guests)))
}

async fn with_details(state: &AppState, ticket: &Ticket, guests: Vec<Guest>, cache: &mut Cache) -> Vec<GuestRow> {
    let now = state.clock().now();
    let fresh = |cache: &Cache, g: &Guest| {
        // Ligar ou desligar muda o endereço, então invalida o que foi lido antes.
        cache.details.get(&g.id).is_some_and(|(at, running, detail)| {
            let ttl = if g.running && detail.ip.is_none() { MISSING_IP_TTL } else { SLOW_TTL };
            *running == g.running && now.saturating_duration_since(*at) < ttl
        })
    };
    let stale: Vec<(GuestRef, bool)> =
        guests.iter().filter(|g| !fresh(cache, g)).map(|g| (g.id.clone(), g.running)).collect();
    let loaded: Vec<_> = stream::iter(stale)
        .map(|(id, running)| async move {
            let target = &id;
            let detail = state.call(|pve| async move { pve.guest_detail(ticket, target).await }).await;
            (id, running, detail)
        })
        .buffer_unordered(PARALLEL_DETAILS)
        .collect()
        .await;
    cache.details.retain(|id, _| guests.iter().any(|g| g.id == *id));
    for (id, running, detail) in loaded {
        // Uma falha aqui não derruba o painel: a linha fica sem endereço até a próxima leitura.
        if let Ok(detail) = detail {
            cache.details.insert(id, (now, running, detail));
        }
    }
    let rows = guests.into_iter().map(|guest| {
        let detail = cache.details.get(&guest.id).map(|(_, _, d)| d);
        GuestRow { ip: detail.and_then(|d| d.ip.clone()), onboot: detail.is_some_and(|d| d.onboot), guest }
    });
    rows.collect()
}

async fn cached_legacy(state: &AppState, ticket: &Ticket, cache: &mut Cache) -> Option<Arc<LegacyData>> {
    let now = state.clock().now();
    if let Some((at, data)) = &cache.legacy
        && now.saturating_duration_since(*at) < SLOW_TTL
    {
        return data.clone();
    }
    let data = match read_legacy(state, ticket).await {
        Ok(data) => Some(Arc::new(data)),
        Err(error) => {
            tracing::debug!(code = error.code, "acesso externo indisponível");
            None
        }
    };
    cache.legacy = Some((now, data.clone()));
    data
}

async fn cached_network(state: &AppState, ticket: &Ticket, cache: &mut Cache) -> Option<Arc<NetworkView>> {
    let now = state.clock().now();
    if let Some((at, view)) = &cache.network
        && now.saturating_duration_since(*at) < NETWORK_TTL
    {
        return view.clone();
    }
    let view = match read_network(state, ticket).await {
        Ok(view) => Some(Arc::new(view)),
        Err(error) => {
            tracing::debug!(code = error.code, "área de rede indisponível");
            None
        }
    };
    cache.network = Some((now, view.clone()));
    view
}

async fn read_network(state: &AppState, ticket: &Ticket) -> Result<NetworkView, ApiError> {
    let auth = admin_ticket(state, ticket).await?;
    let request = NetworkRequest { revision: None, op: NetOp::Show };
    match state.helper().call(Request::Network { auth, request }).await {
        Ok(Response::Network(NetReply::View { view })) => Ok(*view),
        Ok(Response::Error { code: HelperError::Forbidden }) => Err(PveError::Forbidden.into()),
        Ok(_) => Err(ApiError::INTERNAL),
        Err(error) => {
            tracing::error!(%error, "sem conexão com o proxhaven-helper");
            Err(ApiError::INTERNAL)
        }
    }
}

/// O ProxHaven cuida do acesso externo: a troca terminou, ou nunca houve WG Manager.
fn in_charge(view: &NetworkView) -> bool {
    match view.takeover.stage {
        Stage::Done { .. } => true,
        Stage::NotNeeded => !view.forwards.is_empty() || view.tunnels.iter().any(|t| t.id.is_some()),
        _ => false,
    }
}

fn network_alerts(view: &NetworkView) -> Vec<Alert> {
    let port = |id: i64| {
        let forward = view.forwards.iter().find(|f| f.id == id)?;
        Some(format!("{}/{}", forward.port, format!("{:?}", forward.protocol).to_lowercase()))
    };
    let alert =
        |code: &'static str, subject: Option<String>| Some(Alert { code, subject: subject?, value: None, guest: None });
    let found = view.issues.iter().filter_map(|issue| match issue {
        NetIssue::RuleMissing { forward } => alert("network.rule_missing", port(*forward)),
        NetIssue::AddressTaken { forward, .. } => alert("network.address_taken", port(*forward)),
        NetIssue::AddressOutsideLan { forward } => alert("network.address_outside_lan", port(*forward)),
        NetIssue::VpsSilent { vps } => {
            alert("network.vps_silent", view.vps.iter().find(|v| v.id == *vps).map(|v| v.name.clone()))
        }
        NetIssue::TunnelDown { tunnel } => {
            alert("network.tunnel_down", view.tunnels.iter().find(|t| t.id == Some(*tunnel)).map(|t| t.name.clone()))
        }
        NetIssue::LegacyRunning => alert("network.legacy_running", Some("WG Manager".into())),
    });
    found.collect()
}

fn external_of(view: &NetworkView) -> External {
    let rules = view.forwards.iter().map(|f| ExternalRule {
        port: f.port.get(),
        protocols: f.protocol.each().to_vec(),
        server: view.vps.iter().find(|v| v.id == f.vps).map(|v| v.name.clone()),
        target: Some(f.address.to_string()),
        target_port: Some(f.target_port.get()),
        description: f.description.clone().filter(|d| !d.is_empty()),
        enabled: f.enabled,
        vmid: match f.target {
            Target::Guest { vmid } => Some(vmid),
            Target::Address { .. } => None,
        },
    });
    let adopted = view.tunnels.iter().filter(|t| t.id.is_some());
    let routes = adopted.flat_map(|t| {
        t.routes.iter().filter(|r| !r.shadowed).map(move |r| ExternalRoute {
            url: r.host.clone(),
            service: r.service.clone(),
            tunnel: t.name.clone(),
            vmid: match t.place {
                TunnelPlace::Guest { vmid } => Some(vmid),
                _ => None,
            },
        })
    });
    External { rules: rules.collect(), routes: routes.collect() }
}

/// Ticket para o serviço root, só para administradores. Ele confere a permissão de novo.
pub(crate) async fn admin_ticket(state: &AppState, ticket: &Ticket) -> Result<TicketWire, ApiError> {
    let permissions = state.call(|pve| async move { pve.permissions(ticket).await }).await?;
    if !permissions.has("/", "Sys.Modify") {
        return Err(PveError::Forbidden.into());
    }
    let (secret, csrf) = ticket.secrets();
    Ok(TicketWire { userid: ticket.userid.clone(), ticket: secret.expose().to_owned(), csrf: csrf.expose().to_owned() })
}

async fn read_legacy(state: &AppState, ticket: &Ticket) -> Result<LegacyData, ApiError> {
    let auth = admin_ticket(state, ticket).await?;
    match state.helper().call(Request::LegacySnapshot { auth }).await {
        Ok(Response::Legacy(data)) => Ok(data),
        Ok(Response::Error { code: HelperError::NotInstalled }) => Err(ApiError::MIGRATION_NOT_INSTALLED),
        Ok(Response::Error { code: HelperError::UnsupportedSchema }) => Err(ApiError::MIGRATION_UNSUPPORTED),
        Ok(Response::Error { code: HelperError::Forbidden }) => Err(PveError::Forbidden.into()),
        Ok(_) => Err(ApiError::INTERNAL),
        Err(error) => {
            tracing::error!(%error, "sem conexão com o proxhaven-helper");
            Err(ApiError::INTERNAL)
        }
    }
}

fn known_guests(guests: &[GuestRow]) -> Vec<KnownGuest> {
    // Os endereços de WireGuard vêm do banco do WG Manager, que o relatório já consulta.
    let known = |g: &GuestRow| KnownGuest {
        vmid: g.guest.id.vmid,
        name: g.guest.name.clone(),
        ip: g.ip.clone(),
        wg_ips: Vec::new(),
    };
    guests.iter().map(known).collect()
}

/// Fração usada, quando chega ao limite do aviso. Total zero nunca gera aviso.
fn nearly_full(used: u64, total: u64) -> Option<f64> {
    let full = total > 0 && u128::from(used) * 100 >= u128::from(total) * DISK_ALERT_PERCENT;
    full.then(|| used as f64 / total as f64)
}

fn guest_alerts(guests: &[GuestRow]) -> Vec<Alert> {
    let mut alerts = Vec::new();
    for row in guests.iter().filter(|row| !row.guest.template) {
        let alert =
            |code, value| Alert { code, subject: row.guest.name.clone(), value, guest: Some(row.guest.id.clone()) };
        if let Some(used) = row.guest.disk.and_then(|used| nearly_full(used, row.guest.disk_max)) {
            alerts.push(alert("guest.disk_high", Some(used)));
        }
        if row.onboot && !row.guest.running {
            alerts.push(alert("guest.should_run", None));
        }
    }
    alerts
}

fn storage_alerts(storages: &[Storage]) -> Vec<Alert> {
    let full = |s: &Storage| {
        let value = Some(nearly_full(s.used, s.total)?);
        Some(Alert { code: "storage.high", subject: s.name.clone(), value, guest: None })
    };
    storages.iter().filter(|s| s.active).filter_map(full).collect()
}

fn external(data: &LegacyData, guests: &[GuestRow]) -> External {
    let registered = |id: Option<i64>| data.guests.iter().find(|g| Some(g.id) == id).map(|g| g.vmid);
    let by_address = |ip: &str| {
        let current = guests.iter().find(|g| g.ip.as_deref() == Some(ip)).map(|g| g.guest.id.vmid);
        current.or_else(|| data.guests.iter().find(|g| g.wg_ip.as_deref() == Some(ip)).map(|g| g.vmid))
    };
    let rules = data.rules.iter().map(|r| ExternalRule {
        port: r.port,
        protocols: r.protocols.clone(),
        server: data.vps.iter().find(|v| Some(v.id) == r.vps_id).map(|v| v.name.clone()),
        target: r.target_ip.clone(),
        target_port: r.target_port,
        description: r.description.clone().filter(|d| !d.is_empty()),
        enabled: r.enabled,
        vmid: r.vmid.or_else(|| registered(r.guest_id)).or_else(|| by_address(r.target_ip.as_deref()?)),
    });
    let routes = data.routes.iter().map(|route| {
        let tunnel = data.tunnels.iter().find(|t| t.id == route.tunnel_id);
        ExternalRoute {
            url: route.public_url.clone(),
            service: route.service.clone(),
            tunnel: tunnel.map(|t| t.name.clone()).unwrap_or_default(),
            vmid: tunnel.and_then(|t| registered(t.guest_id)),
        }
    });
    External { rules: rules.collect(), routes: routes.collect() }
}
