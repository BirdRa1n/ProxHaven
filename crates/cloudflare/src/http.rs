use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use protocol::network::Grant;
use pve_client::Secret;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use reqwest::{Method, StatusCode};
use rustls_platform_verifier::BuilderVerifierExt;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::{Host, Url};

use crate::CfError;

pub const OFFICIAL_URL: &str = "https://api.cloudflare.com/client/v4";

const TIMEOUT: Duration = Duration::from_secs(10);
/// Muito acima de qualquer conta real; evita repetir para sempre diante de uma resposta estranha.
const MAX_PAGES: usize = 200;
const MAX_MESSAGE: usize = 300;
/// Códigos usados quando o próprio token é inválido, mesmo com status 400.
const TOKEN_ERRORS: [i64; 5] = [6003, 6111, 9106, 9109, 10000];

/// Acesso a uma conta do Cloudflare.
#[derive(Clone)]
pub struct Cloudflare {
    http: reqwest::Client,
    base: Url,
    pub(crate) account: String,
    token: Secret,
}

impl fmt::Debug for Cloudflare {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cloudflare").field("base", &self.base.as_str()).finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    errors: Vec<ApiError>,
    #[serde(default)]
    result: Value,
    result_info: Option<PageInfo>,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct PageInfo {
    per_page: Option<usize>,
    total_count: Option<usize>,
}

/// Uma chamada. `grant` é a permissão que ela exige, usada para explicar uma recusa.
pub(crate) struct Call<'a> {
    pub method: Method,
    pub grant: Grant,
    pub path: &'a [&'a str],
    pub body: Option<Value>,
}

impl Cloudflare {
    /// Exige `https`, exceto para o próprio computador, usado em testes.
    pub fn new(base: Url, account: &str, token: Secret) -> Result<Self, CfError> {
        Self::with_timeout(base, account, token, TIMEOUT)
    }

    fn with_timeout(base: Url, account: &str, token: Secret, timeout: Duration) -> Result<Self, CfError> {
        let loopback = match base.host() {
            Some(Host::Ipv4(ip)) => IpAddr::from(ip).is_loopback(),
            Some(Host::Ipv6(ip)) => IpAddr::from(ip).is_loopback(),
            _ => false,
        };
        if base.scheme() != "https" && !(base.scheme() == "http" && loopback) {
            return Err(CfError::Invalid("endereço da API sem https"));
        }
        if account.is_empty() || !account.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(CfError::Invalid("conta"));
        }
        if token.expose().is_empty() || !token.expose().bytes().all(|b| b.is_ascii_graphic()) {
            return Err(CfError::Invalid("token"));
        }
        let bearer = Secret::new(format!("Bearer {}", token.expose()));
        let mut bearer = HeaderValue::from_str(bearer.expose()).map_err(|_| CfError::Invalid("token"))?;
        bearer.set_sensitive(true);

        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .and_then(|tls| tls.with_platform_verifier())
            .map_err(|_| CfError::Invalid("certificados do sistema"))?
            .with_no_client_auth();
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(tls)
            .https_only(!loopback)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .default_headers(HeaderMap::from_iter([(AUTHORIZATION, bearer)]))
            .build()
            .map_err(|_| CfError::Invalid("cliente HTTP"))?;
        Ok(Self { http, base, account: account.to_owned(), token })
    }

    pub(crate) async fn send<T: DeserializeOwned>(&self, call: Call<'_>) -> Result<T, CfError> {
        self.envelope(&call, &[]).await.and_then(|envelope| parse(envelope.result))
    }

    /// Lê todas as páginas de uma lista.
    pub(crate) async fn list<T: DeserializeOwned>(
        &self,
        grant: Grant,
        path: &[&str],
        filter: &[(&str, &str)],
        per_page: usize,
    ) -> Result<Vec<T>, CfError> {
        let call = Call { method: Method::GET, grant, path, body: None };
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            let (number, size) = (page.to_string(), per_page.to_string());
            let mut query = filter.to_vec();
            query.extend([("page", number.as_str()), ("per_page", size.as_str())]);
            let envelope = self.envelope(&call, &query).await?;
            let items: Vec<T> = parse(envelope.result)?;
            let count = items.len();
            all.extend(items);
            // O Cloudflare pode devolver páginas menores do que as pedidas.
            let info = envelope.result_info;
            let size = info.as_ref().and_then(|i| i.per_page).unwrap_or(per_page);
            let more = match info.and_then(|i| i.total_count) {
                Some(total) => all.len() < total,
                None => count >= size,
            };
            if count == 0 || !more {
                return Ok(all);
            }
        }
        Err(CfError::Api("lista longa demais".into()))
    }

    async fn envelope(&self, call: &Call<'_>, query: &[(&str, &str)]) -> Result<Envelope, CfError> {
        let mut url = self.base.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().extend(call.path);
        }
        let mut request = self.http.request(call.method.clone(), url).query(query);
        if let Some(body) = &call.body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(|_| CfError::Unreachable)?;
        let status = response.status();
        let body = response.bytes().await.map_err(|_| CfError::Unreachable)?;
        let envelope = serde_json::from_slice::<Envelope>(&body);
        match (status, envelope) {
            (status, Ok(envelope)) if status.is_success() && envelope.success => Ok(envelope),
            (status, envelope) => Err(self.refusal(status, call.grant, envelope.ok().map(|e| e.errors))),
        }
    }

    /// `errors` é `None` quando a resposta não está no formato da API.
    fn refusal(&self, status: StatusCode, grant: Grant, errors: Option<Vec<ApiError>>) -> CfError {
        match status.as_u16() {
            401 | 403 => return CfError::Denied(grant),
            404 => return CfError::NotFound,
            429 => return CfError::Limited,
            // 520 a 530 vêm da borda do Cloudflare, sem a API atrás.
            502..=504 | 520..=530 => return CfError::Unreachable,
            _ => {}
        }
        let Some(errors) = errors else {
            return CfError::Api(format!("resposta inesperada (HTTP {})", status.as_u16()));
        };
        if errors.iter().any(|e| TOKEN_ERRORS.contains(&e.code)) {
            return CfError::Denied(grant);
        }
        if errors.is_empty() {
            return CfError::Api(format!("HTTP {}", status.as_u16()));
        }
        let text: Vec<_> = errors.iter().map(|e| format!("{} ({})", e.message, e.code)).collect();
        let text = text.join("; ").replace(self.token.expose(), "***");
        CfError::Api(text.chars().filter(|c| !c.is_control()).take(MAX_MESSAGE).collect())
    }
}

fn parse<T: DeserializeOwned>(result: Value) -> Result<T, CfError> {
    serde_json::from_value(result).map_err(|_| CfError::Api("resposta em formato desconhecido".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn silent_server_times_out() {
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = Url::parse(&format!("http://{}/", silent.local_addr().unwrap())).unwrap();
        let limit = Duration::from_millis(100);
        let client = Cloudflare::with_timeout(base, "conta", Secret::new("token"), limit).unwrap();
        let result = tokio::time::timeout(Duration::from_secs(5), client.tunnels()).await;
        assert_eq!(result.expect("sem tempo limite"), Err(CfError::Unreachable));
    }
}
