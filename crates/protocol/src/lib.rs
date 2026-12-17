//! Mensagens trocadas entre `proxhaven-web` e `proxhaven-helper`.
//!
//! A lista de operações é fechada: não existe "executar comando". Cada conexão leva um pedido e
//! uma resposta, em quadros de tamanho (`u32`, big-endian) seguido de JSON.

pub mod network;

use std::path::PathBuf;
use std::time::Duration;
use std::{fmt, io};

use legacy::LegacyData;
use network::{NetErrorCode, NetReply, NetworkRequest};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;

pub const MAX_REQUEST: usize = 64 * 1024;
pub const MAX_RESPONSE: usize = 8 * 1024 * 1024;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// Para operações que instalam ou mudam várias máquinas.
const SLOW_CALL_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", deny_unknown_fields)]
pub enum Request {
    Status,
    /// Certificado que o Proxmox apresenta na porta 8006.
    ProxmoxCertificate,
    /// Dados do WG Manager e regras de NAT do host. Exige `Sys.Modify` em `/`.
    LegacySnapshot {
        auth: TicketWire,
    },
    /// Área de rede. Exige `Sys.Modify` em `/`, também para ver.
    Network {
        auth: TicketWire,
        request: NetworkRequest,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Response {
    Status {
        version: String,
    },
    Certificate {
        leaf_der: Vec<u8>,
    },
    Legacy(LegacyData),
    Network(NetReply),
    /// Recusa da área de rede, com o detalhe para a interface.
    NetworkRefused {
        code: NetErrorCode,
        detail: Option<String>,
    },
    Error {
        code: HelperError,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HelperError {
    Forbidden,
    BadRequest,
    NotInstalled,
    UnsupportedSchema,
    Internal,
}

/// Ticket do usuário, para o serviço root conferir a permissão por conta própria.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketWire {
    pub userid: String,
    pub ticket: String,
    pub csrf: String,
}

impl fmt::Debug for TicketWire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TicketWire").field("userid", &self.userid).field("ticket", &"***").finish_non_exhaustive()
    }
}

/// Lê os bytes de um quadro. O tamanho é conferido antes de reservar memória.
pub async fn read_frame(reader: &mut (impl AsyncRead + Unpin), max: usize) -> io::Result<Vec<u8>> {
    let size = reader.read_u32().await? as usize;
    if size > max {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "quadro maior que o permitido"));
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body).await?;
    Ok(body)
}

pub async fn write_frame(writer: &mut (impl AsyncWrite + Unpin), message: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    let size = u32::try_from(body.len()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    writer.write_u32(size).await?;
    writer.write_all(&body).await?;
    writer.flush().await
}

fn decode<T: DeserializeOwned>(body: &[u8]) -> io::Result<T> {
    Ok(serde_json::from_slice(body)?)
}

#[derive(Debug, Clone)]
pub struct HelperClient {
    path: PathBuf,
}

impl HelperClient {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub async fn call(&self, request: Request) -> io::Result<Response> {
        let limit = match &request {
            Request::Network { request, .. } if request.op.is_slow() => SLOW_CALL_TIMEOUT,
            _ => CALL_TIMEOUT,
        };
        let call = async {
            let mut stream = UnixStream::connect(&self.path).await?;
            write_frame(&mut stream, &request).await?;
            decode(&read_frame(&mut stream, MAX_RESPONSE).await?)
        };
        tokio::time::timeout(limit, call).await?
    }
}
