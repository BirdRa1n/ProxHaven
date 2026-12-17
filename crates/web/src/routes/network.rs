use std::net::SocketAddr;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, State};
use axum::http::StatusCode;
use protocol::network::{NetErrorCode, NetOp, NetReply, NetworkRequest, NetworkView};
use protocol::{HelperError, Request, Response};
use pve_client::PveError;
use serde_json::Value;

use crate::{ApiError, AppState, CurrentUser, overview};

pub async fn show(State(state): State<AppState>, user: CurrentUser) -> Result<Json<NetworkView>, ApiError> {
    match call(&state, &user, NetworkRequest { revision: None, op: NetOp::Show }).await? {
        NetReply::View { view } => Ok(Json(*view)),
        _ => Err(ApiError::INTERNAL),
    }
}

pub async fn run(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    user: CurrentUser,
    request: Result<Json<NetworkRequest>, JsonRejection>,
) -> Result<Json<NetReply>, ApiError> {
    let Json(request) = request.map_err(|_| ApiError::INVALID_REQUEST)?;
    if request.op.is_read() {
        return call(&state, &user, request).await.map(Json);
    }
    if request.revision.is_none() {
        return Err(ApiError::INVALID_REQUEST);
    }
    let userid = user.ticket(&state).await?.userid;
    let entry = state.db().audit(&userid, &addr.ip().to_string(), &action(&request.op), "")?;
    let result = call(&state, &user, request).await;
    state.db().finish_audit(entry, result.as_ref().map_or_else(|error| error.code, |_| "ok"));
    result.map(Json)
}

/// Nome da operação, sem os dados dela, que podem ter segredos.
fn action(op: &NetOp) -> String {
    let op = serde_json::to_value(op).unwrap_or_default();
    format!("network.{}", op.get("op").and_then(Value::as_str).unwrap_or("unknown"))
}

async fn call(state: &AppState, user: &CurrentUser, request: NetworkRequest) -> Result<NetReply, ApiError> {
    let auth = overview::admin_ticket(state, &user.ticket(state).await?).await?;
    match state.helper().call(Request::Network { auth, request }).await {
        Ok(Response::Network(reply)) => Ok(reply),
        Ok(Response::NetworkRefused { code, detail }) => Err(ApiError { detail, ..refusal(code) }),
        Ok(Response::Error { code: HelperError::Forbidden }) => Err(PveError::Forbidden.into()),
        Ok(Response::Error { code: HelperError::BadRequest }) => Err(ApiError::INVALID_REQUEST),
        Ok(_) => Err(ApiError::INTERNAL),
        Err(error) => {
            tracing::error!(%error, "sem conexão com o proxhaven-helper");
            Err(ApiError::INTERNAL)
        }
    }
}

fn refusal(code: NetErrorCode) -> ApiError {
    use NetErrorCode as E;
    let status = match code {
        E::NotFound => StatusCode::NOT_FOUND,
        E::InvalidTarget | E::AddressUnknown | E::GuestUnsupported => StatusCode::UNPROCESSABLE_ENTITY,
        E::Unreachable | E::Denied | E::CloudflareDenied | E::CloudflareUnreachable | E::CloudflareFailed => {
            StatusCode::BAD_GATEWAY
        }
        E::Failed => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::CONFLICT,
    };
    ApiError::new(status, code.api_code())
}
