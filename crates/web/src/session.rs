use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{FromRequestParts, OriginalUri};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, header};
use pve_client::{PendingTfa, PveError, Ticket};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::live::Live;
use crate::overview::Cache;
use crate::{ApiError, AppState};

pub const COOKIE: &str = "__Host-proxhaven";
const MAX_AGE: Duration = Duration::from_secs(8 * 60 * 60);
const MAX_IDLE: Duration = Duration::from_secs(60 * 60);
/// Tempo sem uso até as áreas sensíveis pedirem a confirmação de novo.
const UNLOCKED: Duration = Duration::from_secs(15 * 60);
const PENDING_AGE: Duration = Duration::from_secs(5 * 60);
/// O ticket do Proxmox vale duas horas; é trocado na metade do prazo.
const RENEW_AFTER: Duration = Duration::from_secs(60 * 60);

/// Identificador aleatório de 256 bits. Quem o conhece usa a sessão, então não aparece em `Debug`.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SessionId(String);

impl SessionId {
    fn random() -> Self {
        Self(random_token())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        let cookies = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok());
        let mut pairs = cookies.flat_map(|c| c.split(';')).filter_map(|pair| pair.trim().split_once('='));
        pairs.find(|(name, _)| *name == COOKIE).map(|(_, value)| Self(value.to_owned()))
    }
}

impl fmt::Debug for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

pub(crate) fn random_token() -> String {
    rand::random::<[u8; 32]>().iter().map(|b| format!("{b:02x}")).collect()
}

pub struct Session {
    pub userid: String,
    pub csrf: String,
    ticket: AsyncMutex<(Ticket, Instant)>,
    created: Instant,
    active: Mutex<Instant>,
    /// Última vez em que as áreas sensíveis foram usadas, depois de confirmar com o segundo fator.
    unlocked: Mutex<Option<Instant>>,
    closed: watch::Sender<bool>,
    pub(crate) cache: AsyncMutex<Cache>,
    pub(crate) live: Live,
}

impl Session {
    fn expired(&self, now: Instant) -> bool {
        let active = *lock(&self.active);
        now.saturating_duration_since(self.created) >= MAX_AGE || now.saturating_duration_since(active) >= MAX_IDLE
    }

    pub fn touch(&self, now: Instant) {
        *lock(&self.active) = now;
    }

    /// O segundo fator acabou de ser conferido.
    pub fn unlock(&self, now: Instant) {
        *lock(&self.unlocked) = Some(now);
    }

    /// Confere se as áreas sensíveis estão liberadas. `using` conta como uso e renova o prazo.
    pub fn is_unlocked(&self, now: Instant, using: bool) -> bool {
        let mut unlocked = lock(&self.unlocked);
        let valid = unlocked.is_some_and(|at| now.saturating_duration_since(at) < UNLOCKED);
        if !valid {
            *unlocked = None;
        } else if using {
            *unlocked = Some(now);
        }
        valid
    }

    /// Termina quando a sessão é encerrada.
    pub async fn closed(&self) {
        let mut closed = self.closed.subscribe();
        let _ = closed.wait_for(|closed| *closed).await;
    }

    /// Ticket válido do Proxmox, renovado quando necessário. Chamadas simultâneas esperam a
    /// mesma renovação.
    async fn ticket(&self, state: &AppState) -> Result<Ticket, PveError> {
        let mut slot = self.ticket.lock().await;
        let now = state.clock().now();
        if now.saturating_duration_since(slot.1) >= RENEW_AFTER {
            let current = slot.0.clone();
            let renewed = state
                .call(|pve| {
                    let current = current.clone();
                    async move { pve.renew(&current).await }
                })
                .await?;
            *slot = (renewed, now);
        }
        Ok(slot.0.clone())
    }
}

#[derive(Default)]
pub struct Sessions {
    open: Mutex<HashMap<SessionId, Arc<Session>>>,
    pending: Mutex<HashMap<SessionId, (PendingTfa, Instant)>>,
}

impl Sessions {
    pub fn create(&self, ticket: Ticket, second_factor: bool, now: Instant) -> SessionId {
        let id = SessionId::random();
        let session = Session {
            userid: ticket.userid.clone(),
            csrf: random_token(),
            ticket: AsyncMutex::new((ticket, now)),
            created: now,
            active: Mutex::new(now),
            unlocked: Mutex::new(second_factor.then_some(now)),
            closed: watch::Sender::new(false),
            cache: AsyncMutex::default(),
            live: Live::default(),
        };
        let mut open = lock(&self.open);
        open.retain(|_, s| !s.expired(now) || close(s));
        open.insert(id.clone(), Arc::new(session));
        id
    }

    /// Sessão em vigor. As vencidas são encerradas aqui.
    pub fn get(&self, id: &SessionId, now: Instant) -> Option<Arc<Session>> {
        let session = lock(&self.open).get(id).cloned()?;
        if session.expired(now) {
            self.remove(id);
            return None;
        }
        Some(session)
    }

    pub fn remove(&self, id: &SessionId) {
        if let Some(session) = lock(&self.open).remove(id) {
            close(&session);
        }
        lock(&self.pending).remove(id);
    }

    pub fn create_pending(&self, tfa: PendingTfa, now: Instant) -> SessionId {
        let id = SessionId::random();
        let mut pending = lock(&self.pending);
        pending.retain(|_, (_, at)| now.saturating_duration_since(*at) < PENDING_AGE);
        pending.insert(id.clone(), (tfa, now));
        id
    }

    pub fn pending(&self, id: &SessionId, now: Instant) -> Option<PendingTfa> {
        let pending = lock(&self.pending);
        let (tfa, at) = pending.get(id)?;
        (now.saturating_duration_since(*at) < PENDING_AGE).then(|| tfa.clone())
    }
}

fn close(session: &Session) -> bool {
    session.closed.send_replace(true);
    false
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Usuário da requisição. Confere a sessão e, em tudo que não for leitura, o token anti-CSRF.
#[derive(Clone)]
pub struct CurrentUser {
    pub userid: String,
    pub id: SessionId,
    pub session: Arc<Session>,
}

pub const ROOT: &str = "root@pam";

impl CurrentUser {
    pub fn require_root(&self) -> Result<(), ApiError> {
        if self.userid == ROOT { Ok(()) } else { Err(ApiError::ROOT_ONLY) }
    }

    pub fn require_unlocked(&self, state: &AppState, using: bool) -> Result<(), ApiError> {
        if self.session.is_unlocked(state.clock().now(), using) { Ok(()) } else { Err(ApiError::LOCKED) }
    }

    /// Ticket do Proxmox para agir em nome do usuário.
    pub async fn ticket(&self, state: &AppState) -> Result<Ticket, ApiError> {
        match self.session.ticket(state).await {
            Err(PveError::Unauthorized) => {
                tracing::info!(user = self.userid, "sessão encerrada: o Proxmox recusou a renovação");
                state.sessions().remove(&self.id);
                Err(ApiError::EXPIRED)
            }
            result => Ok(result?),
        }
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let now = state.clock().now();
        let id = SessionId::from_headers(&parts.headers).ok_or(ApiError::EXPIRED)?;
        let session = state.sessions().get(&id, now).ok_or(ApiError::EXPIRED)?;
        if !matches!(parts.method, Method::GET | Method::HEAD) {
            let sent = parts.headers.get("x-csrf-token").map(|v| v.as_bytes()).unwrap_or_default();
            if !same_bytes(sent, session.csrf.as_bytes()) {
                return Err(ApiError::INVALID_CSRF);
            }
        }
        // A atualização automática não conta como atividade de quem usa o painel.
        let automatic = parts.extensions.get::<OriginalUri>().is_some_and(|uri| uri.path() == "/api/live")
            || parts.headers.contains_key("x-proxhaven-background");
        if !automatic {
            session.touch(now);
        }
        Ok(Self { userid: session.userid.clone(), id, session })
    }
}

/// Usuário que confirmou o segundo fator há pouco. Vem antes de ler o corpo do pedido.
pub struct Unlocked(pub CurrentUser);

impl FromRequestParts<AppState> for Unlocked {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let user = CurrentUser::from_request_parts(parts, state).await?;
        user.require_unlocked(state, !parts.headers.contains_key("x-proxhaven-background"))?;
        Ok(Self(user))
    }
}

/// Comparação sem atalho no primeiro byte diferente.
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |diff, (x, y)| diff | (x ^ y)) == 0
}
