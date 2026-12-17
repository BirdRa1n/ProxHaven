mod auth;

use axum::extract::DefaultBodyLimit;
use axum::routing::{any, get, post};
use axum::{Router, middleware};

use crate::{ApiError, AppState, assets, security};

const MAX_BODY: usize = 64 * 1024;

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/auth/realms", get(auth::realms))
        .route("/auth/login", post(auth::login))
        .route("/auth/totp", post(auth::totp))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me));
    let missing = || async { ApiError::NOT_FOUND };
    Router::new()
        .nest("/api", api)
        .route("/api", any(missing))
        .route("/api/", any(missing))
        .route("/api/{*path}", any(missing))
        .fallback(assets::serve)
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn(security::headers))
        .with_state(state)
}
