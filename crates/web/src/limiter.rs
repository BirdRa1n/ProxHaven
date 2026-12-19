use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const MAX_PER_ADDRESS: usize = 8;
/// Por conta, somando todos os endereços.
const MAX_PER_ACCOUNT: usize = 60;
const WINDOW: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Address(String),
    Account(String),
}

/// Endereço contado como um só. Em IPv6, quem tem um costuma ter o /64 inteiro.
pub fn network_of(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => {
            let [a, b, c, d, ..] = ip.segments();
            format!("{a:x}:{b:x}:{c:x}:{d:x}::/64")
        }
    }
}

/// Limita falhas de login por endereço e por conta.
///
/// O limite da conta não vale para endereços de onde ela já entrou: um estranho errando a senha de
/// propósito não consegue deixar o dono do lado de fora.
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
    pub fn begin(&self, ip: IpAddr, account: &str, known: bool, now: Instant) -> Option<Attempt> {
        let keys = [Key::Address(network_of(ip)), Key::Account(account.to_lowercase())];
        let mut failures = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        failures.retain(|_, times| {
            times.retain(|t| now.saturating_duration_since(*t) < WINDOW);
            !times.is_empty()
        });
        let full = |key: &Key, max: usize| failures.get(key).is_some_and(|t| t.len() >= max);
        if full(&keys[0], MAX_PER_ADDRESS) || !known && full(&keys[1], MAX_PER_ACCOUNT) {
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
