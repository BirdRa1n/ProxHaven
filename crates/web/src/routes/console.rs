use std::net::SocketAddr;

use axum::Json;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, header};
use axum::response::Response;
use pve_client::GuestKind;
use serde::Serialize;

use super::guests::GuestPath;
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
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    user: CurrentUser,
    GuestPath(guest): GuestPath,
) -> Result<Json<ConsoleReply>, ApiError> {
    let target = format!("{}/{}/{}", guest.node, guest.kind.as_str(), guest.vmid);
    let entry = state.db().audit(&user.userid, &addr.ip().to_string(), "console", &target)?;
    let result = async {
        let (ticket, guest) = (&user.ticket(&state).await?, &guest);
        Ok(state.call(|pve| async move { pve.open_console(ticket, guest).await }).await?)
    }
    .await;
    state.db().finish_audit(entry, result.as_ref().map_or_else(|e: &ApiError| e.code, |_| "ok"));
    let ticket = result?;
    let password = ticket.password.as_ref().map(|p| p.expose().to_owned());
    let kind = match guest.kind {
        GuestKind::Lxc => "term",
        GuestKind::Qemu => "vnc",
    };
    let id = state.consoles().add(user.id, guest, ticket, state.clock().now());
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
    let kind = grant.guest.kind;
    let (ticket, grant) = (&user.ticket(&state).await?, &grant);
    let connect = state.call(|pve| async move { pve.console_socket(ticket, &grant.guest, &grant.ticket).await });
    let proxmox = connect.await?;
    let upgrade = upgrade.protocols(["binary"]);
    Ok(upgrade.on_upgrade(move |browser| console::bridge(state, user, kind, browser, proxmox)))
}

fn same_origin(state: &AppState, headers: &HeaderMap) -> bool {
    let text = |name| headers.get(name).and_then(|v| v.to_str().ok());
    let Some(origin) = text(header::ORIGIN) else {
        return false;
    };
    let configured = state.config().origin.as_ref().is_some_and(|o| o.origin().ascii_serialization() == origin);
    configured || text(header::HOST).is_some_and(|host| origin == format!("https://{host}"))
}
