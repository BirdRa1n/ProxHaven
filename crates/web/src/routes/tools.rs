//! Arquivos, Docker, uso de disco e rede do servidor, pelo `proxhaven-tools`.

use std::net::IpAddr;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use files::{FileCode, FileOp, FileReply};
use futures_util::stream;
use protocol::TicketWire;
use protocol::tools::{
    DockerOp, DockerReply, HostNet, HostNetOp, Place, ToolCode, ToolOp, ToolReply, ToolsRequest, Updates, Usage,
};
use serde::Serialize;
use tokio::io::AsyncReadExt;
use tokio::net::UnixStream;

use crate::client_ip::ClientIp;
use crate::session::Unlocked;
use crate::{ApiError, AppState, CurrentUser};

/// Operação que leva conteúdo no corpo, em JSON com tudo que não for ASCII escapado.
const OP_HEADER: &str = "x-proxhaven-op";

fn refusal(code: ToolCode, detail: Option<String>) -> ApiError {
    use ToolCode as T;
    let status = match code {
        T::Forbidden | T::RootOnly | T::File(FileCode::Denied) => StatusCode::FORBIDDEN,
        T::File(FileCode::NotFound) => StatusCode::NOT_FOUND,
        T::File(FileCode::TooLarge) => StatusCode::PAYLOAD_TOO_LARGE,
        T::File(FileCode::NoSpace) => StatusCode::INSUFFICIENT_STORAGE,
        T::BadRequest | T::NetInvalid | T::File(FileCode::InvalidPath) => StatusCode::UNPROCESSABLE_ENTITY,
        T::DockerFailed | T::NetFailed | T::UpdateOffline => StatusCode::SERVICE_UNAVAILABLE,
        T::Internal | T::File(FileCode::Failed) => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::CONFLICT,
    };
    ApiError { detail, ..ApiError::new(status, code.api_code()) }
}

async fn call(
    state: &AppState,
    user: &CurrentUser,
    op: ToolOp,
    body: &[u8],
) -> Result<(ToolReply, UnixStream), ApiError> {
    let ticket = user.ticket(state).await?;
    let (secret, csrf) = ticket.secrets();
    let auth = TicketWire { userid: ticket.userid.clone(), ticket: secret.expose().into(), csrf: csrf.expose().into() };
    match state.tools().call(&ToolsRequest { auth, op }, body).await {
        Ok((ToolReply::Refused { code, detail }, _)) => Err(refusal(code, detail)),
        Ok(reply) => Ok(reply),
        Err(error) => {
            tracing::error!(%error, "sem resposta do proxhaven-tools");
            Err(ApiError::TOOLS_OFFLINE)
        }
    }
}

/// Como [`call`], com registro antes e depois.
async fn recorded(
    state: &AppState,
    user: &CurrentUser,
    ip: IpAddr,
    (action, target): (&str, &str),
    op: ToolOp,
    body: &[u8],
) -> Result<(ToolReply, UnixStream), ApiError> {
    let entry = state.db().audit(&user.userid, &ip.to_string(), action, target)?;
    let result = call(state, user, op, body).await;
    state.db().finish_audit(entry, result.as_ref().map_or_else(|error| error.code, |_| "ok"));
    result
}

/// `host` ou o número de um container.
fn place(text: &str) -> Result<Place, ApiError> {
    match text {
        "host" => Ok(Place::Host),
        vmid => vmid.parse().map(Place::Guest).map_err(|_| ApiError::NOT_FOUND),
    }
}

async fn run_files(
    state: &AppState,
    user: &CurrentUser,
    ip: IpAddr,
    place: Place,
    op: FileOp,
    body: &[u8],
) -> Result<(FileReply, UnixStream), ApiError> {
    if place == Place::Host {
        user.require_root()?;
    }
    // Listar não muda nem revela conteúdo. As partes seguintes de um envio são do mesmo envio.
    let quiet = matches!(op, FileOp::List { .. } | FileOp::Disks | FileOp::TrashList { .. })
        || matches!(op, FileOp::Upload { offset: 1.., .. });
    let (name, path) = op.describe();
    let action = format!("files.{name}");
    let target = match place {
        Place::Host => format!("host:{path}"),
        Place::Guest(vmid) => format!("{vmid}:{path}"),
    };
    let op = ToolOp::Files { place, op };
    let reply = if quiet {
        call(state, user, op, body).await?
    } else {
        recorded(state, user, ip, (&action, &target), op, body).await?
    };
    match reply {
        (ToolReply::Files(reply), rest) => Ok((reply, rest)),
        _ => Err(ApiError::INTERNAL),
    }
}

/// Operações sem conteúdo.
pub async fn files(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Unlocked(user): Unlocked,
    Path(at): Path<String>,
    op: Result<Json<FileOp>, JsonRejection>,
) -> Result<Json<FileReply>, ApiError> {
    let Json(op) = op.map_err(|_| ApiError::INVALID_REQUEST)?;
    if matches!(op, FileOp::Write { .. } | FileOp::Upload { .. } | FileOp::Download { .. }) {
        return Err(ApiError::INVALID_REQUEST);
    }
    run_files(&state, &user, ip, place(&at)?, op, b"").await.map(|(reply, _)| Json(reply))
}

/// Salvar e enviar: a operação vem no cabeçalho e o conteúdo no corpo, sem conversão.
pub async fn content(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Unlocked(user): Unlocked,
    Path(at): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<FileReply>, ApiError> {
    let op = headers.get(OP_HEADER).and_then(|v| serde_json::from_slice(v.as_bytes()).ok());
    let op = op.filter(|op| matches!(op, FileOp::Write { .. } | FileOp::Upload { .. }));
    let op = op.ok_or(ApiError::INVALID_REQUEST)?;
    run_files(&state, &user, ip, place(&at)?, op, &body).await.map(|(reply, _)| Json(reply))
}

#[derive(serde::Deserialize)]
pub struct DownloadForm {
    path: String,
}

#[derive(Serialize)]
pub struct DownloadReply {
    id: String,
}

pub async fn prepare_download(
    State(state): State<AppState>,
    Unlocked(user): Unlocked,
    Path(at): Path<String>,
    Json(form): Json<DownloadForm>,
) -> Result<Json<DownloadReply>, ApiError> {
    let at = place(&at)?;
    if at == Place::Host {
        user.require_root()?;
    }
    let op = FileOp::Download { path: form.path };
    Ok(Json(DownloadReply { id: state.downloads().add(user.id, (at, op), state.clock().now()) }))
}

pub async fn download(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Unlocked(user): Unlocked,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let grant = state.downloads().take(&id, &user.id, state.clock().now());
    let (at, op) = grant.ok_or(ApiError::NOT_FOUND)?;
    let (FileReply::Content { name, size }, rest) = run_files(&state, &user, ip, at, op, b"").await? else {
        return Err(ApiError::INTERNAL);
    };
    let content = stream::try_unfold(rest, |mut rest| async move {
        let mut part = vec![0; 64 * 1024];
        let size = rest.read(&mut part).await?;
        part.truncate(size);
        std::io::Result::Ok((size > 0).then(|| (Bytes::from(part), rest)))
    });
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream")),
        (header::CONTENT_LENGTH, HeaderValue::from(size)),
        (header::CONTENT_DISPOSITION, attachment(&name)),
    ];
    Ok((headers, Body::from_stream(content)).into_response())
}

/// Nome do arquivo com tudo escapado, para ele não poder acrescentar cabeçalhos.
fn attachment(name: &str) -> HeaderValue {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._".contains(&b);
    let escape = |b: u8| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") };
    let name: String = name.bytes().map(escape).collect();
    HeaderValue::from_str(&format!("attachment; filename*=UTF-8''{name}"))
        .unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

pub async fn usage(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(at): Path<String>,
) -> Result<Json<Usage>, ApiError> {
    match call(&state, &user, ToolOp::Usage { place: place(&at)? }, b"").await?.0 {
        ToolReply::Usage(usage) => Ok(Json(usage)),
        _ => Err(ApiError::INTERNAL),
    }
}

pub async fn docker(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    user: CurrentUser,
    Path(vmid): Path<u32>,
    op: Result<Json<DockerOp>, JsonRejection>,
) -> Result<Json<DockerReply>, ApiError> {
    let Json(op) = op.map_err(|_| ApiError::INVALID_REQUEST)?;
    let (name, target) = op.describe();
    let (action, target) = (format!("docker.{name}"), format!("{vmid}:{target}"));
    let reply = if op.is_read() {
        call(&state, &user, ToolOp::Docker { vmid, op }, b"").await?
    } else {
        user.require_unlocked(&state, true)?;
        recorded(&state, &user, ip, (&action, &target), ToolOp::Docker { vmid, op }, b"").await?
    };
    match reply.0 {
        ToolReply::Docker(reply) => Ok(Json(reply)),
        _ => Err(ApiError::INTERNAL),
    }
}

pub async fn host_network(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Unlocked(user): Unlocked,
    op: Result<Json<HostNetOp>, JsonRejection>,
) -> Result<Json<HostNet>, ApiError> {
    let Json(op) = op.map_err(|_| ApiError::INVALID_REQUEST)?;
    user.require_root()?;
    let (action, target) = match &op {
        HostNetOp::Show => ("", String::new()),
        HostNetOp::Apply { name, enabled, v4, v6, .. } => {
            ("hostnet.apply", format!("{name} enabled={enabled} {v4:?} {v6:?}"))
        }
        HostNetOp::Confirm => ("hostnet.confirm", String::new()),
        HostNetOp::Undo => ("hostnet.undo", String::new()),
    };
    let reply = if op == HostNetOp::Show {
        call(&state, &user, ToolOp::HostNet { op }, b"").await?
    } else {
        recorded(&state, &user, ip, (action, &target), ToolOp::HostNet { op }, b"").await?
    };
    match reply.0 {
        ToolReply::HostNet(net) => Ok(Json(net)),
        _ => Err(ApiError::INTERNAL),
    }
}

fn updates_reply((reply, _): (ToolReply, UnixStream)) -> Result<Json<Updates>, ApiError> {
    match reply {
        ToolReply::Updates(updates) => Ok(Json(updates)),
        _ => Err(ApiError::INTERNAL),
    }
}

fn updates_on(state: &AppState) -> Result<(), ApiError> {
    if state.config().check_updates { Ok(()) } else { Err(ApiError::NOT_FOUND) }
}

pub async fn updates(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Updates>, ApiError> {
    updates_on(&state)?;
    updates_reply(call(&state, &user, ToolOp::Updates, b"").await?)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateForm {
    version: String,
}

pub async fn update(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Unlocked(user): Unlocked,
    form: Result<Json<UpdateForm>, JsonRejection>,
) -> Result<Json<Updates>, ApiError> {
    updates_on(&state)?;
    user.require_root()?;
    let Json(UpdateForm { version }) = form.map_err(|_| ApiError::INVALID_REQUEST)?;
    let (entry, op) = (version.clone(), ToolOp::Update { version });
    updates_reply(recorded(&state, &user, ip, ("update.install", &entry), op, b"").await?)
}
