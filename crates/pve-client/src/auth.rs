use std::collections::HashMap;
use std::fmt;
use std::time::Instant;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use zeroize::Zeroizing;

use crate::{PveClient, PveError};

/// Texto que nunca aparece em `Debug` e é apagado da memória ao ser descartado.
#[derive(Clone)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

#[derive(Clone, Debug)]
pub struct Ticket {
    pub userid: String,
    ticket: Secret,
    csrf: Secret,
    pub issued_at: Instant,
}

impl Ticket {
    /// Reconstrói um ticket recebido de outro processo.
    pub fn from_parts(userid: String, ticket: Secret, csrf: Secret) -> Self {
        Self { userid, ticket, csrf, issued_at: Instant::now() }
    }

    /// Ticket e token anti-CSRF, nesta ordem.
    pub fn secrets(&self) -> (&Secret, &Secret) {
        (&self.ticket, &self.csrf)
    }

    pub(crate) fn cookie(&self) -> Secret {
        let value = utf8_percent_encode(self.ticket.expose(), NON_ALPHANUMERIC);
        Secret::new(format!("PVEAuthCookie={value}"))
    }
}

/// Primeira etapa concluída; falta o código do segundo fator.
#[derive(Clone, Debug)]
pub struct PendingTfa {
    pub userid: String,
    challenge: Secret,
}

#[derive(Clone, Debug)]
pub enum Login {
    Done(Ticket),
    NeedsTfa(PendingTfa),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Realm {
    pub id: String,
    pub comment: Option<String>,
    pub default: bool,
}

#[derive(Deserialize)]
struct RawTicket {
    username: String,
    ticket: String,
    #[serde(rename = "CSRFPreventionToken")]
    csrf: String,
    #[serde(rename = "NeedTFA", default)]
    need_tfa: u8,
}

impl From<RawTicket> for Ticket {
    fn from(raw: RawTicket) -> Self {
        Self::from_parts(raw.username, Secret::new(raw.ticket), Secret::new(raw.csrf))
    }
}

impl PveClient {
    pub async fn login(&self, user: &str, realm: &str, password: &Secret) -> Result<Login, PveError> {
        let userid = format!("{user}@{realm}");
        let raw = self.ticket(&[("username", &userid), ("password", password.expose())]).await?;
        Ok(if raw.need_tfa != 0 {
            Login::NeedsTfa(PendingTfa { userid: raw.username, challenge: Secret::new(raw.ticket) })
        } else {
            Login::Done(raw.into())
        })
    }

    pub async fn login_totp(&self, pending: &PendingTfa, code: &str) -> Result<Ticket, PveError> {
        let password = Secret::new(format!("totp:{code}"));
        let raw = self
            .ticket(&[
                ("username", &pending.userid),
                ("password", password.expose()),
                ("tfa-challenge", pending.challenge.expose()),
            ])
            .await?;
        Ok(raw.into())
    }

    /// O Proxmox aceita um ticket ainda válido no lugar da senha.
    pub async fn renew(&self, ticket: &Ticket) -> Result<Ticket, PveError> {
        let raw = self.ticket(&[("username", &ticket.userid), ("password", ticket.ticket.expose())]).await?;
        Ok(raw.into())
    }

    async fn ticket(&self, form: &[(&str, &str)]) -> Result<RawTicket, PveError> {
        self.post(None, &["access", "ticket"], form).await
    }

    pub async fn realms(&self) -> Result<Vec<Realm>, PveError> {
        #[derive(Deserialize)]
        struct Raw {
            realm: String,
            comment: Option<String>,
            #[serde(default)]
            default: u8,
        }
        let raw: Vec<Raw> = self.get(None, &["access", "domains"], &[]).await?;
        Ok(raw.into_iter().map(|r| Realm { id: r.realm, comment: r.comment, default: r.default != 0 }).collect())
    }

    pub async fn permissions(&self, ticket: &Ticket) -> Result<Permissions, PveError> {
        Ok(Permissions(self.get(Some(ticket), &["access", "permissions"], &[]).await?))
    }

    /// Permissões exatas em um caminho, inclusive quando uma regra bloqueia o que viria do pai.
    pub async fn permissions_at(&self, ticket: &Ticket, path: &str) -> Result<Permissions, PveError> {
        let mut found: HashMap<String, HashMap<String, u8>> =
            self.get(Some(ticket), &["access", "permissions"], &[("path", path)]).await?;
        found.entry(path.to_owned()).or_default();
        Ok(Permissions(found))
    }
}

/// Permissões efetivas do usuário, por caminho. O valor indica se elas valem para os filhos.
#[derive(Debug, Clone, Default)]
pub struct Permissions(HashMap<String, HashMap<String, u8>>);

impl Permissions {
    pub fn from_json(value: serde_json::Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(value).map(Self)
    }

    pub fn has(&self, path: &str, privilege: &str) -> bool {
        if let Some(own) = self.0.get(path) {
            return own.contains_key(privilege);
        }
        let mut parent = path;
        while let Some((shorter, _)) = parent.rsplit_once('/') {
            parent = if shorter.is_empty() { "/" } else { shorter };
            if let Some(inherited) = self.0.get(parent) {
                return inherited.get(privilege).is_some_and(|propagates| *propagates != 0);
            }
            if parent == "/" {
                break;
            }
        }
        false
    }
}
