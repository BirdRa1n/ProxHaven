//! Ponte entre o navegador e os consoles do Proxmox.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message as Browser, WebSocket};
use files::FileOp;
use futures_util::{SinkExt, StreamExt};
use protocol::tools::Place;
use pve_client::{ConsoleSocket, ConsoleTarget, ConsoleTicket};
use tokio_tungstenite::tungstenite::Message as Proxmox;

use crate::session::SessionId;
use crate::{AppState, CurrentUser};

const GRANT_AGE: Duration = Duration::from_secs(30);
const SESSION_CHECK: Duration = Duration::from_secs(30);

pub struct Console {
    pub target: ConsoleTarget,
    pub ticket: ConsoleTicket,
}

/// Acessos liberados: cada um vale uma vez, por pouco tempo e só para a sessão que pediu.
pub struct Once<T>(Mutex<HashMap<String, (SessionId, T, Instant)>>);

pub type Grants = Once<Console>;
/// Arquivos prontos para baixar. O navegador baixa por um endereço comum, sem o token anti-CSRF e sem
/// o caminho do arquivo aparecer nele.
pub type Downloads = Once<(Place, FileOp)>;

impl<T> Default for Once<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T> Once<T> {
    pub fn add(&self, session: SessionId, value: T, now: Instant) -> String {
        let id = crate::session::random_token();
        let mut grants = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        grants.retain(|_, (_, _, at)| now.saturating_duration_since(*at) < GRANT_AGE);
        grants.insert(id.clone(), (session, value, now));
        id
    }

    pub fn take(&self, id: &str, session: &SessionId, now: Instant) -> Option<T> {
        let mut grants = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if grants.get(id)?.0 != *session {
            return None;
        }
        grants.remove(id).filter(|(_, _, at)| now.saturating_duration_since(*at) < GRANT_AGE).map(|(_, value, _)| value)
    }
}

/// Repassa os dois lados até um deles fechar ou a sessão terminar.
pub async fn bridge(state: AppState, user: CurrentUser, terminal: bool, browser: WebSocket, proxmox: ConsoleSocket) {
    let (mut to_browser, mut from_browser) = browser.split();
    let (mut to_proxmox, mut from_proxmox) = proxmox.stream.split();
    if !proxmox.early.is_empty() && to_browser.send(Browser::Binary(proxmox.early.into())).await.is_err() {
        return;
    }
    let upstream = async {
        while let Some(Ok(message)) = from_browser.next().await {
            let message = match message {
                Browser::Text(text) => Proxmox::text(text.as_str()),
                Browser::Binary(bytes) => Proxmox::Binary(bytes),
                Browser::Close(_) => break,
                Browser::Ping(_) | Browser::Pong(_) => continue,
            };
            if typed(terminal, message.clone().into_data().as_ref()) {
                let now = state.clock().now();
                user.session.touch(now);
                user.session.is_unlocked(now, true);
            }
            if to_proxmox.send(message).await.is_err() {
                break;
            }
        }
    };
    let downstream = async {
        while let Some(Ok(message)) = from_proxmox.next().await {
            let message = match message {
                Proxmox::Text(text) => Browser::Text(text.as_str().into()),
                Proxmox::Binary(bytes) => Browser::Binary(bytes),
                Proxmox::Close(_) => break,
                _ => continue,
            };
            if to_browser.send(message).await.is_err() {
                break;
            }
        }
    };
    let session_ended = async {
        while state.sessions().get(&user.id, state.clock().now()).is_some() {
            if tokio::time::timeout(SESSION_CHECK, user.session.closed()).await.is_ok() {
                break;
            }
        }
    };
    tokio::select! {
        () = upstream => {}
        () = downstream => {}
        () = session_ended => {}
    }
    let _ = to_browser.send(Browser::Close(None)).await;
    let _ = to_proxmox.close().await;
}

/// Teclado ou mouse. Sinais automáticos do terminal e pedidos de imagem do VNC não contam.
fn typed(terminal: bool, data: &[u8]) -> bool {
    if terminal {
        data.starts_with(b"0:")
    } else {
        // 4 e 5 são teclado e mouse; 255 com 0 é a tecla na extensão do QEMU, usada pelo noVNC.
        matches!(data, [4 | 5, ..] | [255, 0, ..])
    }
}
