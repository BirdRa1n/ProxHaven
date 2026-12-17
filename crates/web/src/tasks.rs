//! Ações em andamento: uma por máquina, acompanhadas até o fim mesmo sem navegador aberto.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use pve_client::{GuestRef, PowerAction, PveError, Ticket, Upid};

use crate::{ApiError, AppState};

/// O ticket usado no acompanhamento vale duas horas.
const MAX_WATCH: Duration = Duration::from_secs(2 * 60 * 60);

#[derive(Default)]
pub struct Running(Mutex<State>);

#[derive(Default)]
struct State {
    serial: u64,
    guests: HashMap<GuestRef, (u64, PowerAction)>,
}

impl Running {
    /// Reserva a máquina. Forçar parada pode interromper um desligamento que não termina.
    fn reserve(&self, guest: &GuestRef, action: PowerAction) -> Option<u64> {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.serial += 1;
        let serial = state.serial;
        match state.guests.entry(guest.clone()) {
            Entry::Vacant(entry) => {
                entry.insert((serial, action));
            }
            Entry::Occupied(mut entry) => {
                let interruptible = matches!(entry.get().1, PowerAction::Shutdown | PowerAction::Reboot);
                if action != PowerAction::Stop || !interruptible {
                    return None;
                }
                entry.insert((serial, action));
            }
        }
        Some(serial)
    }

    fn release(&self, guest: &GuestRef, serial: u64) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if state.guests.get(guest).is_some_and(|(current, _)| *current == serial) {
            state.guests.remove(guest);
        }
    }
}

/// Inicia a ação e registra quem pediu, o alvo e o resultado.
pub async fn power(
    state: &AppState,
    ticket: Ticket,
    ip: &str,
    guest: GuestRef,
    action: PowerAction,
) -> Result<Upid, ApiError> {
    let serial = state.running().reserve(&guest, action).ok_or(ApiError::TASK_BUSY)?;
    // Roda à parte para que fechar o navegador no meio não deixe a ação sem registro.
    let (state, ip) = (state.clone(), ip.to_owned());
    let run = tokio::spawn(async move {
        let target = format!("{}/{}/{}", guest.node, guest.kind.as_str(), guest.vmid);
        let entry = match state.db().audit(&ticket.userid, &ip, action.as_str(), &target) {
            Ok(entry) => entry,
            Err(error) => {
                state.running().release(&guest, serial);
                return Err(ApiError::from(error));
            }
        };
        let (pve_ticket, pve_guest) = (&ticket, &guest);
        match state.call(|pve| async move { pve.power(pve_ticket, pve_guest, action).await }).await {
            Ok(task) => {
                tracing::info!(user = ticket.userid, action = action.as_str(), target, "ação iniciada");
                tokio::spawn(watch(state.clone(), ticket, guest, serial, entry, task.clone()));
                Ok(task)
            }
            Err(error) => {
                let error = ApiError::from(error);
                tracing::warn!(
                    user = ticket.userid,
                    action = action.as_str(),
                    target,
                    code = error.code,
                    "ação recusada"
                );
                state.db().finish_audit(entry, error.detail.as_deref().unwrap_or(error.code));
                state.running().release(&guest, serial);
                Err(error)
            }
        }
    });
    run.await.map_err(|_| ApiError::INTERNAL)?
}

async fn watch(state: AppState, ticket: Ticket, guest: GuestRef, serial: u64, entry: i64, task: Upid) {
    let (ticket, task) = (&ticket, &task);
    let follow = async {
        loop {
            match state.call(|pve| async move { pve.task_status(ticket, task).await }).await {
                Ok(status) if !status.running => return status.message.unwrap_or_else(|| "ok".into()),
                Ok(_) | Err(PveError::Unreachable) => tokio::time::sleep(state.timing().task_poll).await,
                Err(_) => return "unknown".into(),
            }
        }
    };
    let result = tokio::time::timeout(MAX_WATCH, follow).await.unwrap_or_else(|_| "unknown".into());
    state.running().release(&guest, serial);
    state.db().finish_audit(entry, &result);
}
