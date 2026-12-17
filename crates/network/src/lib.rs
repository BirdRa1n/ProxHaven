//! Tipos validados e regras de rede do ProxHaven.
//!
//! Nada aqui acessa arquivos, rede ou processos.

pub mod follow;
pub mod machine;
mod rules;
mod state;
mod types;
pub mod wg;

pub use legacy::Proto;
pub use rules::{Chains, Forward, HostNet, VpsNet, host_chains, restore_input, vps_chains};
pub use state::{ForeignRule, Owner, RuleState, Snapshot, apply_input, hooks_input};
pub use types::{Hostname, Iface, InvalidValue, Name, Path, PortNumber, Protocol, User, WgKey};
