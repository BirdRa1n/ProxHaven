mod common;

use std::net::SocketAddr;
use std::time::Duration;

use axum::http::StatusCode;
use common::{Browser, Fixture, start};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};

const MINUTE: Duration = Duration::from_secs(60);

/// O mesmo servidor, agora em uma porta de verdade, como o WebSocket exige.
async fn serve(fx: &Fixture) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = fx.app.clone().into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await });
    addr
}

async fn open(browser: &mut Browser, guest: &str) -> Value {
    let reply = browser.post(&format!("/api/guests/pve/{guest}/console"), json!({})).await;
    assert_eq!(reply.status, StatusCode::OK, "{reply:?}");
    reply.body
}

async fn connect(
    addr: SocketAddr,
    browser: &Browser,
    id: &Value,
    origin: Option<&str>,
) -> Result<WebSocketStream<TcpStream>, u16> {
    let url = format!("ws://{addr}/api/console/{}", id["id"].as_str().unwrap());
    let mut request = url.into_client_request().unwrap();
    let headers = request.headers_mut();
    headers.insert("cookie", format!("__Host-proxhaven={}", browser.cookie.as_ref().unwrap()).parse().unwrap());
    if let Some(origin) = origin {
        headers.insert("origin", origin.parse().unwrap());
    }
    let tcp = TcpStream::connect(addr).await.unwrap();
    match tokio_tungstenite::client_async(request, tcp).await {
        Ok((socket, _)) => Ok(socket),
        Err(Error::Http(response)) => Err(response.status().as_u16()),
        Err(other) => panic!("{other}"),
    }
}

async fn receive(socket: &mut WebSocketStream<TcpStream>) -> Option<Message> {
    timeout(Duration::from_secs(3), socket.next()).await.expect("resposta em até 3 s")?.ok()
}

#[tokio::test]
async fn term_roundtrip() {
    let fx = start().await;
    let addr = serve(&fx).await;
    let mut browser = fx.login("admin").await;
    let console = open(&mut browser, "lxc/201").await;
    assert_eq!((&console["type"], &console["password"]), (&json!("term"), &Value::Null));
    assert!(!console.to_string().contains("PVEVNC"));
    let mut socket = connect(addr, &browser, &console, Some(&format!("https://{addr}"))).await.unwrap();
    socket.send("0:3:ls\n".into()).await.unwrap();
    assert_eq!(receive(&mut socket).await.unwrap().into_data().as_ref(), b"0:3:ls\n");
}

#[tokio::test]
async fn vnc_roundtrip() {
    let fx = start().await;
    let addr = serve(&fx).await;
    let mut browser = fx.login("admin").await;
    let console = open(&mut browser, "qemu/301").await;
    assert_eq!((&console["type"], &console["password"]), (&json!("vnc"), &json!("vnc-temp")));
    let mut socket = connect(addr, &browser, &console, Some(&format!("https://{addr}"))).await.unwrap();
    socket.send(vec![3, 0, 1].into()).await.unwrap();
    assert_eq!(receive(&mut socket).await.unwrap(), Message::Binary(vec![3, 0, 1].into()));
}

#[tokio::test]
async fn rejects_foreign_origin() {
    let fx = start().await;
    let addr = serve(&fx).await;
    let mut browser = fx.login("admin").await;
    let console = open(&mut browser, "lxc/201").await;
    for origin in [None, Some("https://exemplo.invalid"), Some("null")] {
        assert_eq!(connect(addr, &browser, &console, origin).await.err(), Some(403), "{origin:?}");
    }
    assert!(connect(addr, &browser, &console, Some(&format!("https://{addr}"))).await.is_ok(), "não gasta o acesso");
}

#[tokio::test]
async fn id_is_single_use_and_expires() {
    let fx = start().await;
    let addr = serve(&fx).await;
    let origin = format!("https://{addr}");
    let mut browser = fx.login("admin").await;
    let console = open(&mut browser, "lxc/201").await;
    let _first = connect(addr, &browser, &console, Some(&origin)).await.unwrap();
    assert_eq!(connect(addr, &browser, &console, Some(&origin)).await.err(), Some(403));

    let late = open(&mut browser, "lxc/201").await;
    fx.state.clock().advance(Duration::from_secs(31));
    assert_eq!(connect(addr, &browser, &late, Some(&origin)).await.err(), Some(403));
}

#[tokio::test]
async fn id_belongs_to_session() {
    let fx = start().await;
    let addr = serve(&fx).await;
    let origin = format!("https://{addr}");
    let (mut browser, other) = (fx.login("admin").await, fx.login("admin").await);
    let console = open(&mut browser, "lxc/201").await;
    assert_eq!(connect(addr, &other, &console, Some(&origin)).await.err(), Some(403));
    assert!(connect(addr, &browser, &console, Some(&origin)).await.is_ok());
}

#[tokio::test]
async fn logout_closes_console() {
    let fx = start().await;
    let addr = serve(&fx).await;
    let mut browser = fx.login("admin").await;
    let console = open(&mut browser, "lxc/201").await;
    let mut socket = connect(addr, &browser, &console, Some(&format!("https://{addr}"))).await.unwrap();
    browser.post("/api/auth/logout", json!({})).await;
    assert!(matches!(receive(&mut socket).await, None | Some(Message::Close(_))));
}

#[tokio::test]
async fn typing_counts_as_activity() {
    let fx = start().await;
    let addr = serve(&fx).await;
    let mut browser = fx.login("admin").await;
    let console = open(&mut browser, "lxc/201").await;
    let mut socket = connect(addr, &browser, &console, Some(&format!("https://{addr}"))).await.unwrap();
    for (message, alive) in [("0:1:a", true), ("2", false)] {
        fx.state.clock().advance(40 * MINUTE);
        socket.send(message.into()).await.unwrap();
        receive(&mut socket).await;
        fx.state.clock().advance(40 * MINUTE);
        let status = browser.get("/api/auth/me").await.status;
        assert_eq!(status == StatusCode::OK, alive, "{message}: só digitar conta, não o sinal automático");
    }
}

#[tokio::test]
async fn typing_in_a_vm_counts_as_activity() {
    // Com o QEMU, o noVNC envia as teclas em uma mensagem estendida (255), não na padrão (4).
    let key = vec![255, 0, 0, 1, 0, 0, 0, 97, 0, 0, 0, 30];
    let image_request = vec![3, 1, 0, 0, 0, 0, 4, 0, 3, 0];
    for (message, alive) in [(key, true), (image_request, false)] {
        let fx = start().await;
        let addr = serve(&fx).await;
        let mut browser = fx.login("admin").await;
        let console = open(&mut browser, "qemu/301").await;
        let mut socket = connect(addr, &browser, &console, Some(&format!("https://{addr}"))).await.unwrap();
        fx.state.clock().advance(40 * MINUTE);
        socket.send(message.clone().into()).await.unwrap();
        receive(&mut socket).await;
        fx.state.clock().advance(40 * MINUTE);
        assert_eq!(browser.get("/api/auth/me").await.status == StatusCode::OK, alive, "{message:?}");
    }
}

#[tokio::test]
async fn viewer_cannot_open_console() {
    let fx = start().await;
    let reply = fx.login("viewer").await.post("/api/guests/pve/lxc/201/console", json!({})).await;
    assert_eq!((reply.status, reply.code()), (StatusCode::FORBIDDEN, "pve.forbidden"));
}

#[tokio::test]
async fn console_is_audited() {
    let fx = start().await;
    open(&mut fx.login("admin").await, "lxc/201").await;
    let db = rusqlite::Connection::open(fx.dir.path().join("data/proxhaven.db")).unwrap();
    let row: (String, String) =
        db.query_row("SELECT action, result FROM audit", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(row, ("console".into(), "ok".into()));
}

#[tokio::test]
async fn the_server_terminal_is_only_for_root() {
    let fx = start().await;
    let addr = serve(&fx).await;
    let mut other = fx.login_totp("totp", "pve").await;
    assert_eq!(other.post("/api/nodes/pve/console", json!({})).await.code(), "tools.root_only");

    let mut root = fx.login_totp("root", "pam").await;
    let reply = root.post("/api/nodes/pve/console", json!({})).await;
    assert_eq!((reply.status, &reply.body["type"]), (StatusCode::OK, &json!("term")));
    let mut socket = connect(addr, &root, &reply.body, Some(&format!("https://{addr}"))).await.unwrap();
    socket.send("0:3:ls\n".into()).await.unwrap();
    assert_eq!(receive(&mut socket).await.unwrap().into_data().as_ref(), b"0:3:ls\n");

    fx.state.clock().advance(16 * MINUTE);
    assert_eq!(root.post("/api/nodes/pve/console", json!({})).await.code(), "auth.locked");
}
