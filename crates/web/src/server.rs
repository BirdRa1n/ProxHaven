//! Servidor HTTPS com limites para quem ainda nem entrou no painel.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::http::Request;
use axum_server::accept::Accept;
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use hyper::body::Incoming;
use hyper_util::rt::TokioTimer;
use tokio::net::TcpStream;
use tower::Service;

/// Sem estes limites, conexões paradas esgotariam os arquivos que o processo pode abrir.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub total: usize,
    pub per_address: usize,
    /// Prazo para negociar o HTTPS e para enviar cada pedido.
    pub idle: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { total: 1024, per_address: 128, idle: Duration::from_secs(15) }
    }
}

pub async fn serve(listener: TcpListener, tls: rustls::ServerConfig, app: Router, limits: Limits) -> io::Result<()> {
    let tls = RustlsAcceptor::new(RustlsConfig::from_config(Arc::new(tls))).handshake_timeout(limits.idle);
    let acceptor = Limited { inner: tls, limits, open: Arc::default() };
    let mut server = axum_server::from_tcp(listener)?.acceptor(acceptor).first_request_timeout(limits.idle);
    let http = server.http_builder();
    http.http1().timer(TokioTimer::new()).header_read_timeout(limits.idle);
    // Derruba conexões cujo outro lado sumiu.
    http.http2().timer(TokioTimer::new()).keep_alive_interval(limits.idle).keep_alive_timeout(limits.idle);
    server.serve(app.into_make_service_with_connect_info::<SocketAddr>()).await
}

type Open = Arc<Mutex<HashMap<IpAddr, usize>>>;

/// Vaga de uma conexão, devolvida quando ela termina.
struct Slot {
    open: Open,
    address: IpAddr,
}

impl Slot {
    fn take(open: &Open, address: IpAddr, limits: Limits) -> Option<Self> {
        let mut counts = open.lock().unwrap_or_else(PoisonError::into_inner);
        let current = counts.get(&address).copied().unwrap_or(0);
        if current >= limits.per_address || counts.values().sum::<usize>() >= limits.total {
            return None;
        }
        counts.insert(address, current + 1);
        Some(Self { open: open.clone(), address })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut counts = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = counts.get_mut(&self.address) {
            *count -= 1;
            if *count == 0 {
                counts.remove(&self.address);
            }
        }
    }
}

#[derive(Clone)]
struct Limited {
    inner: RustlsAcceptor,
    limits: Limits,
    open: Open,
}

impl<S: Send + 'static> Accept<TcpStream, S> for Limited {
    type Stream = <RustlsAcceptor as Accept<TcpStream, S>>::Stream;
    type Service = Held<<RustlsAcceptor as Accept<TcpStream, S>>::Service>;
    type Future = Pin<Box<dyn Future<Output = io::Result<(Self::Stream, Self::Service)>> + Send>>;

    fn accept(&self, stream: TcpStream, service: S) -> Self::Future {
        let slot = stream.peer_addr().map(|peer| Slot::take(&self.open, peer.ip().to_canonical(), self.limits));
        let inner = self.inner.clone();
        Box::pin(async move {
            let slot = slot?.ok_or_else(|| io::Error::other("limite de conexões atingido"))?;
            let (stream, service) = inner.accept(stream, service).await?;
            Ok((stream, Held { inner: service, _slot: Arc::new(slot) }))
        })
    }
}

/// Mantém a vaga ocupada enquanto a conexão existir.
#[derive(Clone)]
struct Held<S> {
    inner: S,
    _slot: Arc<Slot>,
}

impl<S: Service<Request<Incoming>>> Service<Request<Incoming>> for Held<S> {
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request<Incoming>) -> Self::Future {
        self.inner.call(request)
    }
}
