use futures_util::{SinkExt, StreamExt};
use rustls::pki_types::ServerName;
use serde::{Deserialize, Deserializer};
use tokio::net::TcpStream;
use tokio::time::{Duration, timeout};
use tokio_rustls::{TlsConnector, client::TlsStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::{GuestKind, GuestRef, PveClient, PveError, Secret, Ticket};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

pub type WsStream = WebSocketStream<TlsStream<TcpStream>>;

/// Autorização temporária para abrir um console.
/// Onde o console abre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsoleTarget {
    Guest(GuestRef),
    /// Terminal do próprio servidor.
    Node(String),
}

impl ConsoleTarget {
    /// Terminal de texto, e não a tela de uma VM.
    pub fn is_terminal(&self) -> bool {
        !matches!(self, Self::Guest(GuestRef { kind: GuestKind::Qemu, .. }))
    }

    fn path(&self, last: &str) -> Vec<String> {
        match self {
            Self::Guest(guest) => guest.path(&[last]),
            Self::Node(node) => ["nodes", node, last].map(str::to_owned).into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConsoleTicket {
    port: u16,
    ticket: Secret,
    user: String,
    /// Senha temporária do VNC, só para VMs.
    pub password: Option<Secret>,
}

pub struct ConsoleSocket {
    pub stream: WsStream,
    /// Saída do terminal que chegou junto com a confirmação de acesso.
    pub early: Vec<u8>,
}

impl PveClient {
    pub async fn open_console(&self, ticket: &Ticket, target: &ConsoleTarget) -> Result<ConsoleTicket, PveError> {
        #[derive(Deserialize)]
        struct Raw {
            #[serde(deserialize_with = "number_or_text")]
            port: u16,
            ticket: String,
            user: String,
            password: Option<String>,
        }
        let raw: Raw = if target.is_terminal() {
            self.post(Some(ticket), &target.path("termproxy"), &[]).await?
        } else {
            let form = [("websocket", "1"), ("generate-password", "1")];
            self.post(Some(ticket), &target.path("vncproxy"), &form).await?
        };
        Ok(ConsoleTicket {
            port: raw.port,
            ticket: Secret::new(raw.ticket),
            user: raw.user,
            password: raw.password.map(Secret::new),
        })
    }

    /// Conecta ao console. Em terminais, também faz a autenticação do terminal.
    pub async fn console_socket(
        &self,
        ticket: &Ticket,
        target: &ConsoleTarget,
        console: &ConsoleTicket,
    ) -> Result<ConsoleSocket, PveError> {
        timeout(CONNECT_TIMEOUT, self.connect_console(ticket, target, console))
            .await
            .map_err(|_| PveError::Unreachable)?
    }

    async fn connect_console(
        &self,
        ticket: &Ticket,
        target: &ConsoleTarget,
        console: &ConsoleTicket,
    ) -> Result<ConsoleSocket, PveError> {
        let mut url = self.endpoint(&target.path("vncwebsocket"));
        url.query_pairs_mut()
            .append_pair("port", &console.port.to_string())
            .append_pair("vncticket", console.ticket.expose());
        let host = url.host_str().ok_or(PveError::Unreachable)?.trim_matches(['[', ']']).to_owned();
        let port = url.port_or_known_default().unwrap_or(443);
        let _ = url.set_scheme("wss");

        let mut request = url.as_str().into_client_request().map_err(|_| PveError::Unreachable)?;
        let mut cookie = HeaderValue::from_str(ticket.cookie().expose()).map_err(|_| PveError::Unauthorized)?;
        cookie.set_sensitive(true);
        request.headers_mut().insert("Cookie", cookie);
        request.headers_mut().insert("Sec-WebSocket-Protocol", HeaderValue::from_static("binary"));

        let tcp = TcpStream::connect((host.as_str(), port)).await.map_err(|_| PveError::Unreachable)?;
        let _ = tcp.set_nodelay(true);
        let name = ServerName::try_from(host).map_err(|_| PveError::Unreachable)?;
        let tls =
            TlsConnector::from(self.tls.clone()).connect(name, tcp).await.map_err(|e| PveError::from_transport(&e))?;
        let (mut stream, _) = tokio_tungstenite::client_async(request, tls).await.map_err(|e| match e {
            WsError::Http(response) => PveError::from_status(response.status().as_u16(), String::new()),
            _ => PveError::Unreachable,
        })?;

        let mut early = Vec::new();
        if target.is_terminal() {
            let hello = format!("{}:{}\n", console.user, console.ticket.expose());
            stream.send(Message::text(hello)).await.map_err(|_| PveError::Unreachable)?;
            let reply = match stream.next().await {
                Some(Ok(message)) => message.into_data(),
                _ => return Err(PveError::Unauthorized),
            };
            early = reply.strip_prefix(b"OK").ok_or(PveError::Unauthorized)?.to_vec();
        }
        Ok(ConsoleSocket { stream, early })
    }
}

/// O Proxmox devolve a porta como número no termproxy e como texto no vncproxy.
fn number_or_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Port {
        Number(u16),
        Text(String),
    }
    match Port::deserialize(deserializer)? {
        Port::Number(port) => Ok(port),
        Port::Text(text) => text.parse().map_err(serde::de::Error::custom),
    }
}
