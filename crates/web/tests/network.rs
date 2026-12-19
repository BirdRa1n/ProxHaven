mod common;

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use common::{Browser, Fixture, start};
use protocol::network::{NetErrorCode, NetReply, NetworkView, SecretText, Stage, TakeoverView};
use protocol::{HelperError, MAX_REQUEST, Request, Response, read_frame, write_frame};
use serde_json::{Value, json};
use tokio::net::UnixListener;

type Seen = Arc<Mutex<Vec<Value>>>;

fn view() -> NetworkView {
    let takeover = TakeoverView { stage: Stage::Idle, findings: vec![], places: vec![], changes_since: vec![] };
    NetworkView {
        revision: 7,
        editable: true,
        vps: vec![],
        forwards: vec![],
        accounts: vec![],
        tunnels: vec![],
        issues: vec![],
        takeover,
    }
}

/// Troca o serviço root por um que sempre dá a mesma resposta e guarda os pedidos.
fn answer(fx: &Fixture, response: Response) -> Seen {
    let path = fx.dir.path().join("helper.sock");
    std::fs::remove_file(&path).unwrap();
    let listener = UnixListener::bind(&path).unwrap();
    let seen = Seen::default();
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let body = read_frame(&mut stream, MAX_REQUEST).await.unwrap();
            let Request::Network { auth, request } = serde_json::from_slice(&body).unwrap() else { panic!() };
            log.lock().unwrap().push(json!({ "user": auth.userid, "request": request }));
            write_frame(&mut stream, &response).await.unwrap();
        }
    });
    seen
}

async fn admin(response: Response) -> (Fixture, Browser, Seen) {
    let fx = start().await;
    let browser = fx.login("admin").await;
    let seen = answer(&fx, response);
    (fx, browser, seen)
}

fn remove() -> Value {
    json!({ "revision": 7, "op": { "op": "remove_forward", "id": 3 } })
}

#[tokio::test]
async fn shows_the_network_to_administrators_only() {
    let (fx, mut browser, seen) = admin(Response::Network(NetReply::View { view: Box::new(view()) })).await;
    let reply = browser.get("/api/network").await;
    assert_eq!((reply.status, &reply.body["revision"]), (StatusCode::OK, &json!(7)));
    assert_eq!(seen.lock().unwrap()[0]["request"]["op"], json!({ "op": "show" }));
    assert_eq!(seen.lock().unwrap()[0]["user"], "admin@pve");

    assert_eq!(fx.browser().get("/api/network").await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(fx.browser().post("/api/network", remove()).await.status, StatusCode::UNAUTHORIZED);
    browser.csrf = None;
    assert_eq!(browser.post("/api/network", remove()).await.code(), "csrf.invalid");
    assert_eq!(seen.lock().unwrap().len(), 1, "nada disso chega ao serviço root");
}

#[tokio::test]
async fn limited_users_are_refused_before_the_helper() {
    let fx = start().await;
    let mut browser = fx.login("viewer").await;
    let seen = answer(&fx, Response::Network(NetReply::View { view: Box::new(view()) }));
    assert_eq!(browser.get("/api/network").await.status, StatusCode::FORBIDDEN);
    assert_eq!(browser.post("/api/network", remove()).await.status, StatusCode::FORBIDDEN);
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn changes_are_forwarded_and_audited() {
    let (fx, mut browser, seen) = admin(Response::Network(NetReply::View { view: Box::new(view()) })).await;
    let reply = browser.post("/api/network", remove()).await;
    assert_eq!((reply.status, &reply.body["reply"]), (StatusCode::OK, &json!("view")));
    assert_eq!(seen.lock().unwrap()[0]["request"], remove());
    let db = rusqlite::Connection::open(fx.dir.path().join("data/proxhaven.db")).unwrap();
    let sql = "SELECT userid, ip, action, result FROM audit";
    let row: (String, String, String, String) =
        db.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
    assert_eq!(row, ("admin@pve".into(), "192.0.2.100".into(), "network.remove_forward".into(), "ok".into()));
}

#[tokio::test]
async fn invalid_requests_never_reach_the_helper() {
    let (_fx, mut browser, seen) = admin(Response::Network(NetReply::View { view: Box::new(view()) })).await;
    for body in [
        json!({ "revision": null, "op": { "op": "remove_forward", "id": 3 } }),
        json!({ "revision": 7, "op": { "op": "run", "command": "id" } }),
        json!({ "revision": 7, "op": { "op": "remove_forward", "id": 3, "path": "/etc" } }),
        json!({}),
    ] {
        let reply = browser.post("/api/network", body.clone()).await;
        assert_eq!((reply.status, reply.code()), (StatusCode::UNPROCESSABLE_ENTITY, "request.invalid"), "{body}");
    }
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn refusals_keep_code_and_detail() {
    for (code, status) in [
        (NetErrorCode::Stale, StatusCode::CONFLICT),
        (NetErrorCode::LegacyActive, StatusCode::CONFLICT),
        (NetErrorCode::PortInUse, StatusCode::CONFLICT),
        (NetErrorCode::NotFound, StatusCode::NOT_FOUND),
        (NetErrorCode::InvalidTarget, StatusCode::UNPROCESSABLE_ENTITY),
        (NetErrorCode::GuestUnsupported, StatusCode::UNPROCESSABLE_ENTITY),
        (NetErrorCode::Unreachable, StatusCode::SERVICE_UNAVAILABLE),
        (NetErrorCode::Denied, StatusCode::SERVICE_UNAVAILABLE),
        (NetErrorCode::CloudflareDenied, StatusCode::SERVICE_UNAVAILABLE),
    ] {
        let refused = Response::NetworkRefused { code, detail: Some("nginx".into()) };
        let (_fx, mut browser, _) = admin(refused).await;
        let reply = browser.post("/api/network", remove()).await;
        assert_eq!((reply.status, reply.code()), (status, code.api_code()));
        assert_eq!(reply.body["detail"], "nginx");
    }
    // Só o helper decide sobre a permissão; a recusa dele não pode virar erro interno.
    let (_fx, mut browser, _) = admin(Response::Error { code: HelperError::Forbidden }).await;
    assert_eq!(browser.get("/api/network").await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn device_configuration_is_not_cached() {
    let text = SecretText("[Interface]".into());
    let (_fx, mut browser, _) = admin(Response::Network(NetReply::Device { text, view: Box::new(view()) })).await;
    let add = json!({ "revision": 7, "op": { "op": "add_device", "vps": 1, "name": "Celular" } });
    let reply = browser.post("/api/network", add).await;
    assert_eq!(reply.body["text"], "[Interface]");
    assert_eq!(reply.headers["cache-control"], "no-store");
}
