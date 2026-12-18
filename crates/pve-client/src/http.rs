use std::sync::Arc;
use std::time::Duration;

use reqwest::{Method, RequestBuilder, Response};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use url::Url;

use crate::{PveError, Ticket, tls};

const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct PveClient {
    http: reqwest::Client,
    pub(crate) tls: Arc<rustls::ClientConfig>,
    pub(crate) base: Url,
}

#[derive(Deserialize)]
struct Envelope<T> {
    data: T,
}

impl PveClient {
    /// `pinned_leaf_der` é o certificado que o Proxmox apresenta, em DER. Nenhum outro é aceito.
    pub fn new(base: Url, pinned_leaf_der: Vec<u8>) -> Result<Self, PveError> {
        let tls = tls::pinned_config(pinned_leaf_der).map_err(|_| PveError::CertificateMismatch)?;
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(tls.clone())
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            // O Proxmox fecha conexões paradas por 5 segundos; reaproveitar uma nesse instante falharia.
            .pool_idle_timeout(Duration::from_secs(3))
            .build()
            .map_err(|_| PveError::Unreachable)?;
        Ok(Self { http, tls: Arc::new(tls), base })
    }

    /// Monta o endereço a partir de segmentos, sempre codificados.
    pub(crate) fn endpoint(&self, segments: &[impl AsRef<str>]) -> Url {
        let mut url = self.base.clone();
        url.set_path("/api2/json");
        if let Ok(mut path) = url.path_segments_mut() {
            path.extend(segments.iter().map(AsRef::as_ref));
        }
        url
    }

    pub(crate) async fn get<T: DeserializeOwned>(
        &self,
        ticket: Option<&Ticket>,
        segments: &[impl AsRef<str>],
        query: &[(&str, &str)],
    ) -> Result<T, PveError> {
        let request = self.http.request(Method::GET, self.endpoint(segments)).query(query);
        send(authorize(request, ticket)).await
    }

    pub(crate) async fn post<T: DeserializeOwned>(
        &self,
        ticket: Option<&Ticket>,
        segments: &[impl AsRef<str>],
        form: &[(&str, &str)],
    ) -> Result<T, PveError> {
        let mut request = self.http.request(Method::POST, self.endpoint(segments)).form(form);
        if let Some(ticket) = ticket {
            request = request.header("CSRFPreventionToken", ticket.secrets().1.expose());
        }
        send(authorize(request, ticket)).await
    }
}

fn authorize(request: RequestBuilder, ticket: Option<&Ticket>) -> RequestBuilder {
    match ticket {
        Some(ticket) => request.header("Cookie", ticket.cookie().expose()),
        None => request,
    }
}

async fn send<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, PveError> {
    // `without_url` evita que o endereço vá parar em mensagens de erro.
    let response = request.send().await.map_err(|e| PveError::from_transport(&e.without_url()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(PveError::from_status(status.as_u16(), error_message(response).await));
    }
    let body = response.bytes().await.map_err(|e| PveError::from_transport(&e.without_url()))?;
    serde_json::from_slice::<Envelope<T>>(&body)
        .map(|envelope| envelope.data)
        .map_err(|e| PveError::Api { status: status.as_u16(), message: format!("resposta inesperada: {e}") })
}

/// A mensagem vem no corpo (`message`) ou apenas na linha de status.
async fn error_message(response: Response) -> String {
    #[derive(Deserialize)]
    struct Body {
        message: String,
    }
    let reason = response
        .extensions()
        .get::<hyper::ext::ReasonPhrase>()
        .map(|r| String::from_utf8_lossy(r.as_bytes()).trim().to_owned());
    let body = response.bytes().await.unwrap_or_default();
    match serde_json::from_slice::<Body>(&body) {
        Ok(body) if !body.message.trim().is_empty() => body.message.trim().to_owned(),
        _ => reason.unwrap_or_default(),
    }
}
