mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use common::{Fixture, start};
use rustls::ClientConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use web::{Limits, tls};

const LIMITS: Limits = Limits { total: 6, per_address: 4, idle: Duration::from_millis(300) };

struct Server {
    addr: SocketAddr,
    tls: TlsConnector,
}

async fn serve(fx: &Fixture) -> Server {
    let (cert, key) = tls::load_or_create(fx.state.config()).unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from_pem_slice(&cert).unwrap()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut client = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    client.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let config = tls::server_config(&cert, &key).unwrap();
    let app = fx.app.clone();
    tokio::spawn(async move { web::serve(listener, config, app, LIMITS).await });
    Server { addr, tls: TlsConnector::from(Arc::new(client)) }
}

impl Server {
    async fn connect(&self) -> std::io::Result<TlsStream<TcpStream>> {
        let tcp = TcpStream::connect(self.addr).await?;
        self.tls.connect(ServerName::try_from("localhost").unwrap(), tcp).await
    }
}

/// O servidor encerrou a conexão dentro do prazo.
async fn closed(stream: &mut (impl AsyncReadExt + Unpin)) -> bool {
    let mut rest = Vec::new();
    timeout(Duration::from_secs(2), stream.read_to_end(&mut rest)).await.is_ok()
}

#[tokio::test]
async fn offers_http2() {
    // Com HTTP/1.1, seis abas com o canal ao vivo aberto travariam o painel no navegador.
    let fx = start().await;
    let stream = serve(&fx).await.connect().await.unwrap();
    assert_eq!(stream.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
}

#[tokio::test]
async fn silent_connections_are_closed() {
    let fx = start().await;
    let server = serve(&fx).await;
    let mut tcp = TcpStream::connect(server.addr).await.unwrap();
    assert!(closed(&mut tcp).await, "sem iniciar o HTTPS");
    let mut tls = server.connect().await.unwrap();
    assert!(closed(&mut tls).await, "sem fazer nenhum pedido");
}

#[tokio::test]
async fn one_address_cannot_take_every_connection() {
    let fx = start().await;
    let server = serve(&fx).await;
    let mut held = Vec::new();
    for _ in 0..LIMITS.per_address {
        held.push(TcpStream::connect(server.addr).await.unwrap());
    }
    sleep(Duration::from_millis(50)).await;
    assert!(server.connect().await.is_err(), "acima do limite");
    drop(held);
    sleep(Duration::from_millis(100)).await;
    assert!(server.connect().await.is_ok(), "a vaga volta quando a conexão termina");
}

#[tokio::test]
async fn slow_requests_are_closed() {
    let fx = start().await;
    let server = serve(&fx).await;
    let mut tls = server.tls.clone();
    let mut http1 = (**tls.config()).clone();
    http1.alpn_protocols = vec![b"http/1.1".to_vec()];
    tls = TlsConnector::from(Arc::new(http1));
    let tcp = TcpStream::connect(server.addr).await.unwrap();
    let mut stream = tls.connect(ServerName::try_from("localhost").unwrap(), tcp).await.unwrap();
    // O primeiro pedido completo não pode liberar a conexão para ficar parada depois.
    stream.write_all(b"GET /api/nada HTTP/1.1\r\nHost: localhost\r\n\r\n").await.unwrap();
    assert!(stream.read(&mut [0; 1024]).await.unwrap() > 0);
    stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nX-Lento:").await.unwrap();
    assert!(closed(&mut stream).await);
}
