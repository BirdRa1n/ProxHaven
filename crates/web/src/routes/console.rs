use std::net::IpAddr;

use axum::Json;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::response::Response;
use pve_client::ConsoleTarget;
use serde::Serialize;

use super::guests::{GuestPath, check_node};
use crate::client_ip::ClientIp;
use crate::console::Console;
use crate::{ApiError, AppState, CurrentUser, console};

#[derive(Serialize)]
pub struct ConsoleReply {
    id: String,
    #[serde(rename = "type")]
    kind: &'static str,
    /// Senha temporária do VNC, que o navegador precisa apresentar.
    password: Option<String>,
}

pub async fn open(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    user: CurrentUser,
    GuestPath(guest): GuestPath,
) -> Result<Json<ConsoleReply>, ApiError> {
    let name = format!("{}/{}/{}", guest.node, guest.kind.as_str(), guest.vmid);
    start(&state, ip, user, ConsoleTarget::Guest(guest), &name).await
}

/// Terminal do servidor: vale por uma senha de root, então pede tudo.
pub async fn open_node(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    user: CurrentUser,
    Path(node): Path<String>,
) -> Result<Json<ConsoleReply>, ApiError> {
    check_node(&node)?;
    user.require_root()?;
    user.require_unlocked(&state, true)?;
    let name = node.clone();
    start(&state, ip, user, ConsoleTarget::Node(node), &name).await
}

async fn start(
    state: &AppState,
    ip: IpAddr,
    user: CurrentUser,
    target: ConsoleTarget,
    name: &str,
) -> Result<Json<ConsoleReply>, ApiError> {
    let entry = state.db().audit(&user.userid, &ip.to_string(), "console", name)?;
    let result = async {
        let (ticket, target) = (&user.ticket(state).await?, &target);
        Ok(state.call(|pve| async move { pve.open_console(ticket, target).await }).await?)
    }
    .await;
    state.db().finish_audit(entry, result.as_ref().map_or_else(|e: &ApiError| e.code, |_| "ok"));
    let ticket = result?;
    let password = ticket.password.as_ref().map(|p| p.expose().to_owned());
    let kind = if target.is_terminal() { "term" } else { "vnc" };
    let id = state.consoles().add(user.id, Console { target, ticket }, state.clock().now());
    Ok(Json(ConsoleReply { id, kind, password }))
}

pub async fn connect(
    State(state): State<AppState>,
    headers: HeaderMap,
    user: CurrentUser,
    Path(id): Path<String>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    // Navegadores não aplicam a política de mesma origem a WebSockets: a conferência é aqui.
    if !same_origin(&state, &headers) {
        return Err(ApiError::INVALID_CSRF);
    }
    let grant = state.consoles().take(&id, &user.id, state.clock().now()).ok_or(ApiError::INVALID_CSRF)?;
    let terminal = grant.target.is_terminal();
    let (ticket, grant) = (&user.ticket(&state).await?, &grant);
    let connect = state.call(|pve| async move { pve.console_socket(ticket, &grant.target, &grant.ticket).await });
    let proxmox = connect.await?;
    let upgrade = upgrade.protocols(["binary"]);
    Ok(upgrade.on_upgrade(move |browser| console::bridge(state, user, terminal, browser, proxmox)))
}

fn same_origin(state: &AppState, headers: &HeaderMap) -> bool {
    let text = |name| headers.get(name).and_then(|v| v.to_str().ok());
    let Some(origin) = text(header::ORIGIN) else {
        return false;
    };
    let configured = state.config().origin.as_ref().is_some_and(|o| o.origin().ascii_serialization() == origin);
    configured || text(header::HOST).is_some_and(|host| origin == format!("https://{host}"))
}
