//! Servidor web do ProxHaven: interface, sessões e API do painel.

mod assets;
mod clock;
mod config;
mod db;
mod error;
mod limiter;
mod routes;
mod security;
mod session;
mod state;
pub mod tls;

pub use config::Config;
pub use error::ApiError;
pub use routes::router;
pub use session::CurrentUser;
pub use state::{AppState, Timing};
