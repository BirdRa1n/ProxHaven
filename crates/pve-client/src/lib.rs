//! Cliente da API do Proxmox VE.
//!
//! Toda chamada usa o ticket do usuário: quem decide o que ele pode fazer é o Proxmox.

mod auth;
mod error;
mod http;
mod tls;

pub use auth::{Login, PendingTfa, Permissions, Realm, Secret, Ticket};
pub use error::PveError;
pub use http::PveClient;
