use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use pve_client::PveError;
use serde::Serialize;

/// Erro devolvido à interface, que traduz o código. `detail` traz a mensagem técnica original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub detail: Option<String>,
}

impl ApiError {
    pub const fn new(status: StatusCode, code: &'static str) -> Self {
        Self { status, code, detail: None }
    }

    pub const EXPIRED: Self = Self::new(StatusCode::UNAUTHORIZED, "auth.expired");
    pub const INVALID_LOGIN: Self = Self::new(StatusCode::UNAUTHORIZED, "auth.invalid");
    pub const INVALID_TOTP: Self = Self::new(StatusCode::UNAUTHORIZED, "auth.totp_invalid");
    pub const RATE_LIMITED: Self = Self::new(StatusCode::TOO_MANY_REQUESTS, "auth.rate_limited");
    /// A área exige confirmar a identidade de novo.
    pub const LOCKED: Self = Self::new(StatusCode::FORBIDDEN, "auth.locked");
    pub const TFA_REQUIRED: Self = Self::new(StatusCode::FORBIDDEN, "auth.tfa_required");
    pub const ROOT_ONLY: Self = Self::new(StatusCode::FORBIDDEN, "tools.root_only");
    pub const TOOLS_OFFLINE: Self = Self::new(StatusCode::SERVICE_UNAVAILABLE, "tools.offline");
    pub const INVALID_CSRF: Self = Self::new(StatusCode::FORBIDDEN, "csrf.invalid");
    pub const NOT_FOUND: Self = Self::new(StatusCode::NOT_FOUND, "not_found");
    pub const INVALID_REQUEST: Self = Self::new(StatusCode::UNPROCESSABLE_ENTITY, "request.invalid");
    pub const TASK_BUSY: Self = Self::new(StatusCode::CONFLICT, "task.busy");
    pub const MIGRATION_NOT_INSTALLED: Self = Self::new(StatusCode::NOT_FOUND, "migration.not_installed");
    pub const MIGRATION_UNSUPPORTED: Self = Self::new(StatusCode::CONFLICT, "migration.unsupported");
    pub const INTERNAL: Self = Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal");
}

// Falha de quem está atrás do painel é 503, nunca 502 ou 504: o Cloudflare troca o corpo dessas duas por uma
// página dele, e a interface perde o código do erro.
impl From<PveError> for ApiError {
    fn from(error: PveError) -> Self {
        match error {
            PveError::Unauthorized => Self::EXPIRED,
            PveError::Forbidden => Self::new(StatusCode::FORBIDDEN, "pve.forbidden"),
            PveError::NotFound => Self::new(StatusCode::NOT_FOUND, "guest.not_found"),
            PveError::Unreachable => Self::new(StatusCode::SERVICE_UNAVAILABLE, "pve.unreachable"),
            PveError::CertificateMismatch => Self::new(StatusCode::SERVICE_UNAVAILABLE, "pve.certificate"),
            PveError::Api { message, .. } => {
                Self { detail: Some(message), ..Self::new(StatusCode::SERVICE_UNAVAILABLE, "pve.error") }
            }
        }
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(error: rusqlite::Error) -> Self {
        tracing::error!(%error, "falha no banco do painel");
        Self::INTERNAL
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        #[derive(Serialize)]
        struct Body {
            code: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            detail: Option<String>,
        }
        (self.status, Json(Body { code: self.code, detail: self.detail })).into_response()
    }
}
