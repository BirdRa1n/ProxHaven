//! API do Cloudflare simulada, usada apenas em testes.
//!
//! Os formatos seguem a documentação pública da API v4. Nomes e endereços são fictícios.

mod routes;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{Value, json};
use tokio::task::AbortHandle;
use url::Url;

/// Conta dona dos túneis e das zonas iniciais.
pub const ACCOUNT: &str = "0000000000000000000000000000acc1";
/// Único token aceito.
pub const TOKEN: &str = "cf-token-de-teste";
/// Túnel configurado pela API, que já existe no início.
pub const TUNNEL: &str = "11111111-1111-4111-8111-111111111111";
/// Túnel configurado por um arquivo na máquina.
pub const LOCAL_TUNNEL: &str = "22222222-2222-4222-8222-222222222222";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    None,
    Read,
    Write,
}

#[derive(Debug, Clone)]
pub struct MockTunnel {
    pub id: String,
    pub name: String,
    pub status: String,
    /// `cloudflare` ou `local`.
    pub config_src: String,
    /// `Value::Null` em um túnel nunca configurado.
    pub config: Value,
}

#[derive(Debug, Clone)]
pub struct MockZone {
    pub id: String,
    pub name: String,
    pub account: String,
    /// Campo antigo da API, que pode vir vazio.
    pub permissions: Vec<String>,
}

/// Resposta fixa para as chamadas que contêm `call`, como `GET /zones`.
#[derive(Debug, Clone)]
pub struct Canned {
    pub call: String,
    pub status: u16,
    pub body: String,
}

#[derive(Debug)]
pub struct State {
    pub tunnels: Vec<MockTunnel>,
    pub zones: Vec<MockZone>,
    /// Zona e registro, no formato da API.
    pub records: Vec<(String, Value)>,
    pub tunnel_access: Access,
    pub dns_access: Access,
    pub canned: Vec<Canned>,
    /// Limita o tamanho das páginas, mesmo que o cliente peça mais.
    pub page_cap: usize,
    pub(crate) calls: Vec<String>,
    pub(crate) serial: u32,
}

impl State {
    pub fn add_zone(&mut self, name: &str) {
        let id = format!("zone-{name}");
        self.zones.push(MockZone { id, name: name.into(), account: ACCOUNT.into(), permissions: Vec::new() });
    }

    /// Cria um registro com proxy na zona indicada e devolve o `id`.
    pub fn add_record(&mut self, zone: &str, kind: &str, name: &str, content: &str) -> String {
        self.serial += 1;
        let id = format!("rec{}", self.serial);
        let record = json!({ "id": id, "type": kind, "name": name, "content": content, "proxied": true, "ttl": 1 });
        self.records.push((format!("zone-{zone}"), record));
        id
    }

    /// Registros de um nome, como `TIPO conteúdo`.
    pub fn dns(&self, name: &str) -> Vec<String> {
        let text = |r: &Value, key: &str| r[key].as_str().unwrap_or_default().to_owned();
        let found = self.records.iter().filter(|(_, r)| r["name"] == name);
        found.map(|(_, r)| format!("{} {}", text(r, "type"), text(r, "content"))).collect()
    }

    pub fn tunnel(&mut self, id: &str) -> &mut MockTunnel {
        self.tunnels.iter_mut().find(|t| t.id == id).expect("túnel do simulador")
    }

    pub fn reply(&mut self, call: &str, status: u16, body: &str) {
        self.canned.push(Canned { call: call.into(), status, body: body.into() });
    }
}

#[derive(Clone)]
pub struct MockCloudflare {
    addr: SocketAddr,
    state: Arc<Mutex<State>>,
    server: AbortHandle,
}

impl MockCloudflare {
    /// Inicia em uma porta livre, em HTTP e só neste computador.
    pub async fn start() -> Self {
        let state = Arc::new(Mutex::new(initial_state()));
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.expect("porta do simulador");
        let addr = listener.local_addr().expect("endereço do simulador");
        let router = routes::router(state.clone());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.expect("simulador") });
        Self { addr, state, server: server.abort_handle() }
    }

    pub fn url(&self) -> Url {
        Url::parse(&format!("http://{}/client/v4", self.addr)).expect("endereço válido")
    }

    /// Chamadas recebidas, no formato `GET /caminho?consulta`.
    pub fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }

    /// Só as chamadas que alteram algo.
    pub fn writes(&self) -> Vec<String> {
        self.calls().into_iter().filter(|call| !call.starts_with("GET ")).collect()
    }

    pub fn clear_calls(&self) {
        self.state().calls.clear();
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("estado do simulador")
    }

    pub fn stop(&self) {
        self.server.abort();
    }
}

fn initial_state() -> State {
    let tunnel = |id: &str, name: &str, status: &str, config_src: &str, config| MockTunnel {
        id: id.into(),
        name: name.into(),
        status: status.into(),
        config_src: config_src.into(),
        config,
    };
    let mut state = State {
        tunnels: vec![
            tunnel(TUNNEL, "web-demo", "healthy", "cloudflare", Value::Null),
            tunnel(LOCAL_TUNNEL, "por-arquivo", "down", "local", Value::Null),
        ],
        zones: Vec::new(),
        records: Vec::new(),
        tunnel_access: Access::Write,
        dns_access: Access::Write,
        canned: Vec::new(),
        page_cap: usize::MAX,
        calls: Vec::new(),
        serial: 0,
    };
    state.add_zone("example.com");
    state
}
