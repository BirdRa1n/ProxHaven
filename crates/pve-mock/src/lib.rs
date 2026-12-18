//! Servidor Proxmox simulado, usado apenas em testes.
//!
//! Os formatos das respostas seguem um Proxmox VE 9 real. Nomes e endereços são fictícios.

mod data;
mod routes;

use std::collections::{BTreeMap, HashMap};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard};

use axum_server::Handle;
use axum_server::tls_rustls::RustlsConfig;
use url::Url;

pub use data::{MockGuest, MockStorage};

/// Senha de todas as contas do simulador.
pub const PASSWORD: &str = "senha-de-teste";
/// Código aceito pela conta com segundo fator.
pub const TOTP: &str = "123456";

#[derive(Debug)]
pub struct State {
    pub guests: BTreeMap<u32, MockGuest>,
    pub storages: Vec<MockStorage>,
    /// Responde 503 em tudo, como o Proxmox durante uma reinicialização.
    pub offline: bool,
    /// Recusa a renovação de tickets.
    pub refuse_renewal: bool,
    /// Responde 401 a qualquer ticket.
    pub refuse_tickets: bool,
    /// Faz as próximas tarefas terminarem com este erro.
    pub task_error: Option<String>,
    /// Quantas consultas uma tarefa passa em execução antes de terminar.
    pub task_polls: u32,
    pub(crate) calls: Vec<String>,
    pub(crate) tickets: HashMap<String, String>,
    pub(crate) tasks: HashMap<String, data::MockTask>,
    pub(crate) consoles: HashMap<String, u32>,
    pub(crate) serial: u32,
}

#[derive(Clone)]
pub struct MockPve {
    addr: SocketAddr,
    leaf_der: Vec<u8>,
    state: Arc<Mutex<State>>,
    handle: Handle<SocketAddr>,
}

impl MockPve {
    /// Inicia em uma porta livre.
    pub async fn start() -> Self {
        Self::start_on(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await
    }

    pub async fn start_on(addr: SocketAddr) -> Self {
        let cert = self_signed();
        let leaf_der = cert.cert.der().to_vec();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut tls = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versões de TLS")
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.cert.der().clone()],
                rustls::pki_types::PrivateKeyDer::Pkcs8(cert.signing_key.serialize_der().into()),
            )
            .expect("certificado do simulador");
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];

        let state = Arc::new(Mutex::new(data::initial_state()));
        let handle = Handle::new();
        let server = axum_server::bind_rustls(addr, RustlsConfig::from_config(Arc::new(tls)))
            .handle(handle.clone())
            .serve(routes::router(state.clone()).into_make_service());
        tokio::spawn(server);
        let addr = handle.listening().await.expect("porta do simulador");
        Self { addr, leaf_der, state, handle }
    }

    pub fn url(&self) -> Url {
        Url::parse(&format!("https://{}", self.addr)).expect("endereço válido")
    }

    pub fn leaf_der(&self) -> Vec<u8> {
        self.leaf_der.clone()
    }

    /// Chamadas recebidas, no formato `GET /caminho`.
    pub fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }

    pub fn count(&self, call: &str) -> usize {
        self.state().calls.iter().filter(|c| *c == call).count()
    }

    pub fn clear_calls(&self) {
        self.state().calls.clear();
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("estado do simulador")
    }

    pub fn stop(&self) {
        self.handle.shutdown();
    }
}

/// Certificado autoassinado para `localhost`.
pub fn self_signed() -> rcgen::CertifiedKey<rcgen::KeyPair> {
    rcgen::generate_simple_self_signed(vec!["localhost".into(), "127.0.0.1".into()]).expect("gerar certificado")
}

/// Certificado em PEM, como o Proxmox guarda em disco.
pub fn pem(der: &[u8]) -> String {
    pem::encode(&pem::Pem::new("CERTIFICATE", der))
}
