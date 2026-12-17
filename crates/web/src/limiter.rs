use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const MAX_FAILURES: usize = 8;
const WINDOW: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Address(IpAddr),
    Account(String),
}

/// Limita falhas de login por endereço e por conta.
///
/// Cada tentativa ocupa uma vaga antes de ir ao Proxmox e só a devolve se não for uma falha de
/// senha. Assim, tentativas simultâneas não passam do limite.
#[derive(Debug, Default)]
pub struct Limiter(Mutex<HashMap<Key, Vec<Instant>>>);

#[derive(Debug)]
pub struct Attempt {
    keys: [Key; 2],
    at: Instant,
}

impl Limiter {
    pub fn begin(&self, ip: IpAddr, account: &str, now: Instant) -> Option<Attempt> {
        let keys = [Key::Address(ip.to_canonical()), Key::Account(account.to_lowercase())];
        let mut failures = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        failures.retain(|_, times| {
            times.retain(|t| now.saturating_duration_since(*t) < WINDOW);
            !times.is_empty()
        });
        if keys.iter().any(|k| failures.get(k).is_some_and(|t| t.len() >= MAX_FAILURES)) {
            return None;
        }
        for key in &keys {
            failures.entry(key.clone()).or_default().push(now);
        }
        Some(Attempt { keys, at: now })
    }

    /// A tentativa não foi uma falha de senha.
    pub fn forgive(&self, attempt: Attempt) {
        let mut failures = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for key in &attempt.keys {
            if let Some(times) = failures.get_mut(key)
                && let Some(index) = times.iter().position(|t| *t == attempt.at)
            {
                times.swap_remove(index);
            }
        }
    }
}
