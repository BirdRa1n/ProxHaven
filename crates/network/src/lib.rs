//! Tipos validados e regras de rede do ProxHaven.
//!
//! Nada aqui acessa arquivos, rede ou processos.

mod types;

pub use legacy::Proto;
pub use types::{Hostname, Iface, InvalidValue, Name, Path, PortNumber, Protocol, User, WgKey};
