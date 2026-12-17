use std::fmt;
use std::net::Ipv4Addr;
use std::num::NonZeroU16;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};

use crate::Proto;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("valor inválido")]
pub struct InvalidValue;

/// Texto que só existe depois de conferido, inclusive quando vem em JSON.
macro_rules! checked_text {
    ($(#[$doc:meta])* $name:ident, $valid:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = InvalidValue;

            fn try_from(text: String) -> Result<Self, InvalidValue> {
                let valid: fn(&str) -> bool = $valid;
                if valid(&text) { Ok(Self(text)) } else { Err(InvalidValue) }
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

checked_text!(
    /// Nome ou descrição livre. Nunca é usado em comandos.
    Name,
    |text| !text.trim().is_empty() && text.chars().count() <= 60 && !text.chars().any(char::is_control)
);
checked_text!(
    /// Interface de rede do Linux.
    Iface,
    |text| plain(text, 15, "_.-") && !matches!(text, "." | "..")
);
checked_text!(
    /// Usuário do sistema usado no SSH.
    User,
    |text| plain(text, 32, "_-")
);
checked_text!(
    /// Domínio ou endereço IPv4.
    Hostname,
    is_hostname
);
checked_text!(
    /// Chave do WireGuard em base64. Só para chaves públicas: aparece em `Debug`.
    WgKey,
    |text| text.len() == 44 && BASE64_STANDARD.decode(text).is_ok_and(|key| key.len() == 32)
);

/// Letras, números e os sinais indicados, sem começar com `-`, que viraria uma opção.
fn plain(text: &str, max: usize, signs: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || signs.contains(c);
    (1..=max).contains(&text.len()) && !text.starts_with('-') && text.chars().all(allowed)
}

fn is_hostname(text: &str) -> bool {
    if text.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return text.parse::<Ipv4Addr>().is_ok();
    }
    text.len() <= 253 && text.split('.').all(|label| plain(label, 63, "-") && !label.ends_with('-'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PortNumber(NonZeroU16);

impl PortNumber {
    pub fn new(port: u16) -> Option<Self> {
        NonZeroU16::new(port).map(Self)
    }

    pub fn get(self) -> u16 {
        self.0.get()
    }
}

impl fmt::Display for PortNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    Tcp,
    Udp,
    Both,
}

impl Protocol {
    pub fn each(self) -> &'static [Proto] {
        match self {
            Self::Tcp => &[Proto::Tcp],
            Self::Udp => &[Proto::Udp],
            Self::Both => &[Proto::Tcp, Proto::Udp],
        }
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.each().iter().any(|p| other.each().contains(p))
    }
}

/// Caminho do tráfego depois da VPS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Path {
    /// VPS → máquina com WireGuard próprio.
    Direct,
    /// VPS → servidor Proxmox → máquina na rede local.
    Host,
}
