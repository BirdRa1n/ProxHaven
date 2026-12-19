mod auth;
mod console;
mod guests;
mod network;
mod overview;

use axum::extract::DefaultBodyLimit;
use axum::routing::{any, get, post, put};
use axum::{Router, middleware};

use crate::{ApiError, AppState, assets, security};

const MAX_BODY: usize = 64 * 1024;

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/auth/realms", get(auth::realms))
        .route("/auth/login", post(auth::login))
        .route("/auth/totp", post(auth::totp))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/me", get(auth::me))
        .route("/overview", get(overview::show))
        .route("/live", get(overview::live))
        .route("/migration", get(overview::migration))
        .route("/network", get(network::show).post(network::run))
        .route("/prefs", put(overview::save_prefs))
        .route("/nodes/{node}/history", get(guests::node_history))
        .route("/nodes/{node}/tasks", get(guests::node_tasks))
        .route("/guests/{node}/{kind}/{vmid}", get(guests::show))
        .route("/guests/{node}/{kind}/{vmid}/history", get(guests::history))
        .route("/guests/{node}/{kind}/{vmid}/power", post(guests::power))
        .route("/guests/{node}/{kind}/{vmid}/console", post(console::open))
        .route("/console/{id}", get(console::connect))
        .route("/tasks/{task}", get(guests::task))
        .route("/tasks/{task}/log", get(guests::task_log));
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
