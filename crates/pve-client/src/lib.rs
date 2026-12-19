//! Cliente da API do Proxmox VE.
//!
//! Toda chamada usa o ticket do usuário: quem decide o que ele pode fazer é o Proxmox.

mod auth;
mod console;
mod error;
mod guests;
mod http;
mod metrics;
mod tasks;
mod tls;

pub use auth::{Login, PendingTfa, Permissions, Realm, Secret, Ticket};
pub use console::{ConsoleSocket, ConsoleTarget, ConsoleTicket, WsStream};
pub use error::PveError;
pub use guests::{Guest, GuestDetail, GuestKind, GuestRef, Node, Storage};
pub use http::PveClient;
pub use metrics::{Sample, Timeframe};
pub use tasks::{InvalidUpid, LogLine, PowerAction, TaskEntry, TaskStatus, Upid};
