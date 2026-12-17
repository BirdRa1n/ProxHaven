mod common;

use std::time::Duration;

use common::start;
use protocol::{HelperError, Request, Response, TicketWire};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::time::Instant;

/// Envia bytes crus e devolve tudo o que o serviço responder até fechar a conexão.
async fn raw(socket: &std::path::Path, bytes: &[u8]) -> Vec<u8> {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    let _ = stream.write_all(bytes).await;
    let mut reply = Vec::new();
    let _ = stream.read_to_end(&mut reply).await;
    reply
}

fn frame(json: &str) -> Vec<u8> {
    [&(json.len() as u32).to_be_bytes()[..], json.as_bytes()].concat()
}

#[tokio::test]
async fn status_works() {
    let fx = start(|_| {}).await;
    let reply = fx.client.call(Request::Status).await.unwrap();
    assert_eq!(reply, Response::Status { version: env!("CARGO_PKG_VERSION").into() });
}

#[tokio::test]
async fn returns_the_proxmox_certificate() {
    let fx = start(|_| {}).await;
    let reply = fx.client.call(Request::ProxmoxCertificate).await.unwrap();
    assert_eq!(reply, Response::Certificate { leaf_der: fx.mock.leaf_der() });
}

#[tokio::test]
async fn custom_certificate_wins() {
    let fx = start(|_| {}).await;
    let custom = pve_mock::self_signed().cert.der().to_vec();
    std::fs::write(fx.dir.path().join("pveproxy-ssl.pem"), pve_mock::pem(&custom)).unwrap();
    let reply = fx.client.call(Request::ProxmoxCertificate).await.unwrap();
    assert_eq!(reply, Response::Certificate { leaf_der: custom });
}

#[tokio::test]
async fn rejects_other_uid() {
    let fx = start(|c| c.allowed_uid += 1).await;
    assert!(raw(&fx.socket, &frame(r#"{"op":"Status"}"#)).await.is_empty());
}

#[tokio::test]
async fn rejects_unknown_operation() {
    let fx = start(|_| {}).await;
    for bad in [r#"{"op":"Exec","cmd":"id"}"#, r#"{"op":"LegacySnapshot","path":"/etc/shadow"}"#, "lixo"] {
        let reply = raw(&fx.socket, &frame(bad)).await;
        let reply: Response = serde_json::from_slice(&reply[4..]).unwrap();
        assert_eq!(reply, Response::Error { code: HelperError::BadRequest }, "{bad}");
    }
}

#[tokio::test]
async fn rejects_oversized_frame() {
    let fx = start(|_| {}).await;
    let begin = Instant::now();
    assert!(raw(&fx.socket, &(1u32 << 30).to_be_bytes()).await.is_empty());
    assert!(begin.elapsed() < Duration::from_secs(2), "deve recusar pelo tamanho, sem esperar os dados");
}

#[tokio::test]
async fn legacy_requires_admin() {
    let fx = start(|_| {}).await;
    let forbidden = Response::Error { code: HelperError::Forbidden };
    assert_eq!(fx.legacy("viewer").await, forbidden);
    let auth = TicketWire { userid: "admin@pve".into(), ticket: "PVE:admin@pve:falso".into(), csrf: "x".into() };
    assert!(!format!("{auth:?}").contains("falso"));
    assert_eq!(fx.client.call(Request::LegacySnapshot { auth }).await.unwrap(), forbidden);
}

#[tokio::test(start_paused = true)]
async fn slow_client_times_out() {
    let fx = start(|_| {}).await;
    let begin = Instant::now();
    assert!(raw(&fx.socket, &[0, 0]).await.is_empty());
    assert_eq!(begin.elapsed().as_secs(), 5);
}

#[tokio::test]
async fn replaces_stale_socket() {
    let fx = start(|c| drop(std::os::unix::net::UnixListener::bind(&c.socket).unwrap())).await;
    assert!(fx.client.call(Request::Status).await.is_ok());
}
