use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use legacy::MigrationReport;
use serde::Deserialize;

use crate::live;
use crate::overview::{self, Overview};
use crate::{ApiError, AppState, CurrentUser};

const LANGUAGES: [&str; 3] = ["pt-BR", "en", "es"];

pub async fn show(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Overview>, ApiError> {
    Ok(Json(overview::load(&state, &user).await?))
}

pub async fn live(State(state): State<AppState>, user: CurrentUser) -> impl IntoResponse {
    live::stream(state, user)
}

pub async fn migration(State(state): State<AppState>, user: CurrentUser) -> Result<Json<MigrationReport>, ApiError> {
    Ok(Json(overview::migration(&state, &user).await?))
}

#[derive(Deserialize)]
pub struct Prefs {
    language: String,
}

pub async fn save_prefs(
    State(state): State<AppState>,
    user: CurrentUser,
    form: Result<Json<Prefs>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(prefs) = form.map_err(|_| ApiError::INVALID_REQUEST)?;
    if !LANGUAGES.contains(&prefs.language.as_str()) {
        return Err(ApiError::INVALID_REQUEST);
    }
    state.db().set_language(&user.userid, &prefs.language)?;
    Ok(StatusCode::NO_CONTENT)
}
