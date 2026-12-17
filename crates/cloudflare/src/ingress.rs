use network::Hostname;
use protocol::network::{Scheme, Service};
use serde_json::{Map, Value, json};

use crate::CfError;

/// Configuração de um túnel, com tudo que o Cloudflare devolveu, inclusive o que o painel não conhece.
#[derive(Debug, Clone, PartialEq)]
pub struct Ingress(Value);

/// Entrada com endereço público.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub host: String,
    /// Expressão regular que limita a entrada a alguns caminhos.
    pub path: Option<String>,
    pub service: String,
    /// Uma entrada anterior já atende tudo que esta atenderia.
    pub shadowed: bool,
}

impl Ingress {
    /// `null` é a configuração de um túnel recém-criado.
    pub fn from_config(config: Value) -> Result<Self, CfError> {
        let mut config = if config.is_null() { Value::Object(Map::new()) } else { config };
        let unknown = || CfError::Api("configuração do túnel em formato desconhecido".into());
        let rules = config.as_object_mut().ok_or_else(unknown)?.entry("ingress").or_insert(Value::Null);
        if rules.is_null() {
            *rules = json!([]);
        }
        if rules.is_array() { Ok(Self(config)) } else { Err(unknown()) }
    }

    pub fn config(&self) -> &Value {
        &self.0
    }

    fn rules(&self) -> &[Value] {
        self.0["ingress"].as_array().map_or(&[], Vec::as_slice)
    }

    /// Endereços na ordem em que são avaliados, sem a regra final.
    pub fn entries(&self) -> Vec<Entry> {
        let rules = self.rules();
        let with_host = rules.iter().enumerate().filter(|(_, rule)| !host_of(rule).is_empty());
        with_host
            .map(|(at, rule)| Entry {
                host: host_of(rule),
                path: path_of(rule).map(str::to_owned),
                service: rule["service"].as_str().unwrap_or_default().to_owned(),
                shadowed: rules[..at].iter().any(|earlier| {
                    covers(&host_of(earlier), &host_of(rule))
                        && (path_of(earlier).is_none() || path_of(earlier) == path_of(rule))
                }),
            })
            .collect()
    }

    /// Aponta o endereço para o serviço e devolve se algo mudou. As opções da entrada são mantidas.
    pub fn set(&mut self, host: &Hostname, service: &Service) -> bool {
        let before = self.0.clone();
        let (host, service) = (host.as_str().to_ascii_lowercase(), service_url(service));
        if let Value::Array(rules) = &mut self.0["ingress"] {
            if !rules.last().is_some_and(is_final) {
                rules.push(json!({ "service": "http_status:404" }));
            }
            if let Some(rule) = rules.iter_mut().find(|rule| is_whole(rule, &host)) {
                rule["service"] = json!(service);
            } else {
                // Antes da regra final e de um curinga que atenderia o endereço no lugar desta.
                let hidden = |rule: &Value| path_of(rule).is_none() && covers(&host_of(rule), &host);
                let at = rules.iter().position(hidden).unwrap_or(rules.len() - 1);
                rules.insert(at, json!({ "hostname": host, "service": service }));
            }
        }
        self.0 != before
    }

    /// Tira o endereço, inclusive repetido, e devolve se algo mudou. Entradas com caminho ficam.
    pub fn remove(&mut self, host: &Hostname) -> bool {
        let host = host.as_str().to_ascii_lowercase();
        let before = self.rules().len();
        if let Value::Array(rules) = &mut self.0["ingress"] {
            rules.retain(|rule| !is_whole(rule, &host));
        }
        self.rules().len() != before
    }
}

fn host_of(rule: &Value) -> String {
    rule["hostname"].as_str().unwrap_or_default().to_ascii_lowercase()
}

fn path_of(rule: &Value) -> Option<&str> {
    rule["path"].as_str().filter(|path| !path.is_empty())
}

fn is_final(rule: &Value) -> bool {
    matches!(host_of(rule).as_str(), "" | "*") && path_of(rule).is_none()
}

/// Entrada deste endereço, sem limite de caminho.
fn is_whole(rule: &Value, host: &str) -> bool {
    host_of(rule) == host && path_of(rule).is_none()
}

/// Se um `hostname` do túnel, que pode ser `*.example.com` ou vazio, atende o endereço.
fn covers(pattern: &str, host: &str) -> bool {
    match pattern.strip_prefix('*') {
        Some(suffix) => host.ends_with(suffix),
        None => pattern.is_empty() || pattern == host,
    }
}

const SCHEMES: [(Scheme, &str, Option<u16>); 5] = [
    (Scheme::Http, "http", Some(80)),
    (Scheme::Https, "https", Some(443)),
    (Scheme::Tcp, "tcp", None),
    (Scheme::Ssh, "ssh", Some(22)),
    (Scheme::Rdp, "rdp", Some(3389)),
];

fn service_url(service: &Service) -> String {
    let name = SCHEMES.iter().find(|(scheme, ..)| *scheme == service.scheme).map_or("http", |(_, name, _)| name);
    format!("{name}://{}:{}", service.host, service.port)
}

/// `None` quando o serviço tem algo que o painel não sabe representar.
pub(crate) fn parse_service(text: &str) -> Option<Service> {
    let (name, address) = text.split_once("://")?;
    let (scheme, _, default) = SCHEMES.into_iter().find(|(_, known, _)| *known == name)?;
    let (host, port) = match address.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (address, default?),
    };
    Some(Service { scheme, host: host.to_owned().try_into().ok()?, port: network::PortNumber::new(port)? })
}
