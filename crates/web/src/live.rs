//! Atualização contínua da tela. Só consulta o Proxmox enquanto há alguém olhando.

use std::convert::Infallible;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::{self, Stream};
use serde_json::json;
use tokio::sync::watch;

use crate::overview::{self, Overview};
use crate::{ApiError, AppState, CurrentUser};

#[derive(Clone, Default)]
pub struct Snapshot {
    serial: u64,
    overview: Option<Arc<Overview>>,
    /// Horário dos últimos dados, quando o Proxmox parou de responder.
    stale_since: Option<u64>,
    expired: bool,
}

/// Canal de uma sessão, dividido entre as abas abertas.
pub struct Live {
    channel: watch::Sender<Snapshot>,
    polling: std::sync::Mutex<bool>,
}

impl Default for Live {
    fn default() -> Self {
        Self { channel: watch::Sender::new(Snapshot::default()), polling: false.into() }
    }
}

impl Live {
    fn subscribe(&self) -> (watch::Receiver<Snapshot>, bool) {
        let mut polling = self.polling.lock().unwrap_or_else(PoisonError::into_inner);
        let receiver = self.channel.subscribe();
        (receiver, !std::mem::replace(&mut *polling, true))
    }

    /// A consulta terminou: quem abrir o painel depois começa outra.
    fn stop(&self) {
        *self.polling.lock().unwrap_or_else(PoisonError::into_inner) = false;
    }

    /// Encerra a consulta, a menos que alguém tenha aberto o painel neste meio-tempo.
    fn stop_if_unused(&self) -> bool {
        let mut polling = self.polling.lock().unwrap_or_else(PoisonError::into_inner);
        if self.channel.receiver_count() == 0 {
            *polling = false;
        }
        !*polling
    }
}

/// Recusas seguidas do Proxmox até desistir da sessão. Uma só pode ser passageira.
const MAX_REFUSALS: u32 = 3;

pub fn stream(state: AppState, user: CurrentUser) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let (receiver, start) = user.session.live.subscribe();
    if start {
        tokio::spawn(poll(state, user));
    }
    let events = stream::unfold(Some((receiver, Sent::default())), |listener| async move {
        let (mut receiver, mut sent) = listener?;
        loop {
            let event = sent.next(&receiver.borrow_and_update());
            match event {
                Some((event, true)) => return Some((Ok(event), None)),
                Some((event, false)) => return Some((Ok(event), Some((receiver, sent)))),
                None => receiver.changed().await.ok()?,
            }
        }
    });
    Sse::new(events).keep_alive(KeepAlive::default())
}

/// O que uma aba já recebeu.
#[derive(Default)]
struct Sent {
    serial: u64,
    stale: bool,
}

impl Sent {
    /// Próximo evento e se ele é o último.
    fn next(&mut self, now: &Snapshot) -> Option<(Event, bool)> {
        if now.expired {
            return Some((Event::default().event("expired").data("{}"), true));
        }
        if let Some(overview) = &now.overview
            && now.serial != self.serial
        {
            (self.serial, self.stale) = (now.serial, false);
            let event = Event::default().event("overview").json_data(&**overview);
            return Some((event.unwrap_or_default(), false));
        }
        if let Some(since) = now.stale_since
            && !self.stale
        {
            self.stale = true;
            let data = json!({ "since": since }).to_string();
            return Some((Event::default().event("stale").data(data), false));
        }
        None
    }
}

async fn poll(state: AppState, user: CurrentUser) {
    let live = &user.session.live;
    // Descarta o que sobrou da última vez em que o painel esteve aberto.
    live.channel.send_modify(|s| *s = Snapshot { serial: s.serial, ..Snapshot::default() });
    let (mut failures, mut refusals) = (0, 0);
    loop {
        let active = state.sessions().get(&user.id, state.clock().now()).is_some();
        let result = if active { overview::load(&state, &user).await } else { Err(ApiError::EXPIRED) };
        let delay = match result {
            Ok(overview) => {
                (failures, refusals) = (0, 0);
                live.channel.send_modify(|s| {
                    *s = Snapshot { serial: s.serial + 1, overview: Some(Arc::new(overview)), ..Snapshot::default() };
                });
                state.timing().poll
            }
            Err(ApiError::EXPIRED) if !active || refusals + 1 >= MAX_REFUSALS => {
                state.sessions().remove(&user.id);
                live.stop();
                live.channel.send_modify(|s| s.expired = true);
                return;
            }
            Err(error) => {
                tracing::debug!(code = error.code, failures, "painel sem atualização");
                live.channel.send_modify(|s| {
                    let last = s.overview.as_ref().map_or_else(overview::now_millis, |o| o.at);
                    s.stale_since.get_or_insert(last);
                });
                failures += 1;
                refusals = if error == ApiError::EXPIRED { refusals + 1 } else { 0 };
                retry_delay(failures, state.timing().poll, state.timing().retry_max)
            }
        };
        tokio::select! {
            () = tokio::time::sleep(delay) => {}
            () = user.session.closed() => {}
            () = live.channel.closed() => {
                if live.stop_if_unused() {
                    return;
                }
            }
        }
    }
}

/// Intervalos crescentes: 5, 10, 20 e 40 segundos, até o limite.
fn retry_delay(failures: u32, base: Duration, max: Duration) -> Duration {
    base.saturating_mul(1 << (failures - 1).min(16)).min(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_get_slower_up_to_a_limit() {
        let delay = |n| retry_delay(n, Duration::from_secs(5), Duration::from_secs(60)).as_secs();
        assert_eq!([1, 2, 3, 4, 5, 100].map(delay), [5, 10, 20, 40, 60, 60]);
    }
}
