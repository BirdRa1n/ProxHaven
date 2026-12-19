use std::net::SocketAddr;

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{ConnectInfo, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use pve_client::{
    Guest, GuestDetail, GuestKind, GuestRef, LogLine, PowerAction, PveError, Sample, Storage, TaskEntry, TaskStatus,
    Timeframe, Upid,
};
use serde::{Deserialize, Serialize};

use crate::{ApiError, AppState, CurrentUser, tasks};

/// Máquina indicada no endereço. Só aceita nomes de servidor válidos.
pub struct GuestPath(pub GuestRef);

impl FromRequestParts<AppState> for GuestPath {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        #[derive(Deserialize)]
        struct Raw {
            node: String,
            kind: GuestKind,
            vmid: u32,
        }
        let Path(raw) = Path::<Raw>::from_request_parts(parts, state).await.map_err(|_| ApiError::NOT_FOUND)?;
        check_node(&raw.node)?;
        Ok(Self(GuestRef { node: raw.node, kind: raw.kind, vmid: raw.vmid }))
    }
}

fn check_node(node: &str) -> Result<(), ApiError> {
    let valid = !node.is_empty() && node.len() <= 63 && node.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if valid { Ok(()) } else { Err(ApiError::NOT_FOUND) }
}

#[derive(Serialize)]
pub struct GuestPage {
    guest: Guest,
    detail: GuestDetail,
    storages: Vec<Storage>,
    can: Can,
}

#[derive(Serialize)]
struct Can {
    power: bool,
    console: bool,
}

pub async fn show(
    State(state): State<AppState>,
    user: CurrentUser,
    GuestPath(id): GuestPath,
) -> Result<Json<GuestPage>, ApiError> {
    let (ticket, id) = (&user.ticket(&state).await?, &id);
    let path = &format!("/vms/{}", id.vmid);
    let ((_, guests, storages), permissions) = tokio::try_join!(
        state.call(|pve| async move { pve.resources(ticket).await }),
        state.call(|pve| async move { pve.permissions_at(ticket, path).await }),
    )?;
    let guest = guests.into_iter().find(|g| g.id == *id).ok_or(PveError::NotFound)?;
    let detail = state.call(|pve| async move { pve.guest_detail(ticket, id).await }).await?;
    let can = Can { power: permissions.has(path, "VM.PowerMgmt"), console: permissions.has(path, "VM.Console") };
    Ok(Json(GuestPage { guest, detail, storages, can }))
}

/// `?range=day|week|month`; sem ele, as últimas 24 horas.
#[derive(Deserialize)]
pub struct HistoryQuery {
    #[serde(default)]
    range: Timeframe,
}

fn timeframe(query: Result<Query<HistoryQuery>, QueryRejection>) -> Result<Timeframe, ApiError> {
    query.map(|Query(q)| q.range).map_err(|_| ApiError::INVALID_REQUEST)
}

pub async fn history(
    State(state): State<AppState>,
    user: CurrentUser,
    GuestPath(id): GuestPath,
    query: Result<Query<HistoryQuery>, QueryRejection>,
) -> Result<Json<Vec<Sample>>, ApiError> {
    let span = timeframe(query)?;
    let (ticket, id) = (&user.ticket(&state).await?, &id);
    Ok(Json(state.call(|pve| async move { pve.guest_history(ticket, id, span).await }).await?))
}

pub async fn node_history(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(node): Path<String>,
    query: Result<Query<HistoryQuery>, QueryRejection>,
) -> Result<Json<Vec<Sample>>, ApiError> {
    check_node(&node)?;
    let span = timeframe(query)?;
    let (ticket, node) = (&user.ticket(&state).await?, node.as_str());
    Ok(Json(state.call(|pve| async move { pve.node_history(ticket, node, span).await }).await?))
}

#[derive(Deserialize)]
pub struct PowerForm {
    action: PowerAction,
}

#[derive(Serialize)]
pub struct PowerReply {
    task: Upid,
}

pub async fn power(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    user: CurrentUser,
    GuestPath(id): GuestPath,
    form: Result<Json<PowerForm>, JsonRejection>,
) -> Result<Json<PowerReply>, ApiError> {
    let Json(form) = form.map_err(|_| ApiError::INVALID_REQUEST)?;
    let ticket = user.ticket(&state).await?;
    let task = tasks::power(&state, ticket, &addr.ip().to_string(), id, form.action).await?;
    Ok(Json(PowerReply { task }))
}

pub async fn task(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(task): Path<String>,
) -> Result<Json<TaskStatus>, ApiError> {
    let task: &Upid = &task.parse().map_err(|_| ApiError::NOT_FOUND)?;
    let ticket = &user.ticket(&state).await?;
    Ok(Json(state.call(|pve| async move { pve.task_status(ticket, task).await }).await?))
}

/// Quantas tarefas recentes o painel mostra por nó.
const TASK_LIMIT: u32 = 30;
/// Linhas do registro por leitura. Uma cópia de segurança grande passa disso: o painel lê em partes.
const LOG_LIMIT: u32 = 500;

pub async fn node_tasks(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(node): Path<String>,
) -> Result<Json<Vec<TaskEntry>>, ApiError> {
    check_node(&node)?;
    let (ticket, node) = (&user.ticket(&state).await?, node.as_str());
    Ok(Json(state.call(|pve| async move { pve.node_tasks(ticket, node, TASK_LIMIT).await }).await?))
}

#[derive(Deserialize)]
pub struct LogQuery {
    #[serde(default)]
    start: u32,
}

pub async fn task_log(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(task): Path<String>,
    query: Result<Query<LogQuery>, QueryRejection>,
) -> Result<Json<Vec<LogLine>>, ApiError> {
    let task: &Upid = &task.parse().map_err(|_| ApiError::NOT_FOUND)?;
    let Query(LogQuery { start }) = query.map_err(|_| ApiError::INVALID_REQUEST)?;
    let ticket = &user.ticket(&state).await?;
    Ok(Json(state.call(|pve| async move { pve.task_log(ticket, task, start, LOG_LIMIT).await }).await?))
}
