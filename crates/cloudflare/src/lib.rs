//! Cliente da API do Cloudflare.
//!
//! A configuração de um túnel é compartilhada com quem usa o site do Cloudflare. Por isso, toda
//! mudança parte do que está lá e altera só o endereço pedido.

mod dns;
mod error;
mod http;
mod ingress;
mod routes;
mod tunnels;

pub use dns::{Record, Zone};
pub use error::CfError;
pub use http::{Cloudflare, OFFICIAL_URL};
pub use ingress::{Entry, Ingress};
pub use routes::RouteChange;
pub use tunnels::Tunnel;
