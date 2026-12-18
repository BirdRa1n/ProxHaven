use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{AppendHeaders, IntoResponse};
use pve_client::{Login, PveError, Secret};
use serde::{Deserialize, Serialize};

use crate::limiter::Attempt;
use crate::session::{COOKIE, CurrentUser, SessionId};
use crate::{ApiError, AppState};

#[derive(Serialize)]
pub struct Realm {
    id: String,
    comment: Option<String>,
    default: bool,
}

pub async fn realms(State(state): State<AppState>) -> Result<Json<Vec<Realm>>, ApiError> {
    let realms = state.call(|pve| async move { pve.realms().await }).await?;
    Ok(Json(realms.into_iter().map(|r| Realm { id: r.id, comment: r.comment, default: r.default }).collect()))
}

#[derive(Deserialize)]
pub struct LoginForm {
    username: String,
    realm: String,
    password: String,
}

#[derive(Serialize)]
pub struct LoginReply {
    /// Falta o código do segundo fator.
    totp: bool,
}

pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<LoginForm>,
) -> Result<impl IntoResponse, ApiError> {
    let valid_user =
        |u: &str| !u.is_empty() && u.len() <= 64 && !u.contains([':', '/']) && !u.contains(char::is_whitespace);
    let valid_realm =
        |r: &str| !r.is_empty() && r.len() <= 32 && r.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if !valid_user(&form.username) || !valid_realm(&form.realm) {
        return Err(ApiError::INVALID_LOGIN);
    }
    let account = format!("{}@{}", form.username, form.realm);
    let now = state.clock().now();
    let attempt = state.limiter().begin(addr.ip(), &account, now).ok_or(ApiError::RATE_LIMITED)?;

    let password = Secret::new(form.password);
    let (user, realm, password) = (form.username.as_str(), form.realm.as_str(), &password);
    let result = state.call(|pve| async move { pve.login(user, realm, password).await }).await;
    let login = settle(&state, attempt, result, &account, addr, ApiError::INVALID_LOGIN)?;

    // Um identificador novo a cada etapa impede que um cookie plantado antes do login seja usado.
    if let Some(old) = SessionId::from_headers(&headers) {
        state.sessions().remove(&old);
    }
    let (id, totp) = match login {
        Login::Done(ticket) => (state.sessions().create(ticket, now), false),
        Login::NeedsTfa(pending) => (state.sessions().create_pending(pending, now), true),
    };
    Ok((set_cookie(id.expose()), Json(LoginReply { totp })))
}

#[derive(Deserialize)]
pub struct TotpForm {
    code: String,
}

pub async fn totp(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(form): Json<TotpForm>,
) -> Result<impl IntoResponse, ApiError> {
    let now = state.clock().now();
    let id = SessionId::from_headers(&headers).ok_or(ApiError::EXPIRED)?;
    let pending = state.sessions().pending(&id, now).ok_or(ApiError::EXPIRED)?;
    let attempt = state.limiter().begin(addr.ip(), &pending.userid, now).ok_or(ApiError::RATE_LIMITED)?;

    let (pending, code) = (&pending, form.code.trim());
    let result = state.call(|pve| async move { pve.login_totp(pending, code).await }).await;
    let ticket = settle(&state, attempt, result, &pending.userid, addr, ApiError::INVALID_TOTP)?;
    state.sessions().remove(&id);
    let id = state.sessions().create(ticket, now);
    Ok((set_cookie(id.expose()), Json(LoginReply { totp: false })))
}

/// Registra o resultado e mantém no limite apenas as recusas de senha ou código.
fn settle<T>(
    state: &AppState,
    attempt: Attempt,
    result: Result<T, PveError>,
    account: &str,
    addr: SocketAddr,
    refused: ApiError,
) -> Result<T, ApiError> {
    match result {
        Err(PveError::Unauthorized) => {
            tracing::warn!(account, ip = %addr.ip(), "login recusado");
            Err(refused)
        }
        Err(error) => {
            state.limiter().forgive(attempt);
            Err(error.into())
        }
        Ok(value) => {
            state.limiter().forgive(attempt);
            tracing::info!(account, ip = %addr.ip(), "credenciais aceitas");
            Ok(value)
        }
    }
}

pub async fn logout(State(state): State<AppState>, user: CurrentUser) -> impl IntoResponse {
    state.sessions().remove(&user.id);
    (
        StatusCode::NO_CONTENT,
        AppendHeaders([(
            header::SET_COOKIE,
            format!("{COOKIE}=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0"),
        )]),
    )
}

#[derive(Serialize)]
pub struct Me {
    userid: String,
    csrf: String,
    language: Option<String>,
    capabilities: Capabilities,
}

#[derive(Serialize)]
struct Capabilities {
    /// `Sys.Modify` em `/`: pode ver o acesso externo e a migração.
    admin: bool,
}

pub async fn me(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Me>, ApiError> {
    let ticket = &user.ticket(&state).await?;
    let permissions = state.call(|pve| async move { pve.permissions(ticket).await }).await?;
    Ok(Json(Me {
        language: state.db().language(&user.userid)?,
        csrf: user.session.csrf.clone(),
        userid: user.userid,
        capabilities: Capabilities { admin: permissions.has("/", "Sys.Modify") },
    }))
}

fn set_cookie(value: &str) -> AppendHeaders<[(header::HeaderName, String); 1]> {
    AppendHeaders([(header::SET_COOKIE, format!("{COOKIE}={value}; Path=/; Secure; HttpOnly; SameSite=Strict"))])
}
