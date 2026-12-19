mod common;

use axum::body::{Body, to_bytes};
use axum::http::{Method, StatusCode, header};
use common::{Browser, Fixture, Reply, start, start_config};
use files::FileOp;
use protocol::tools::{DockerOp, HostNetOp, Place, ToolOp};
use serde_json::{Value, json};
use tower::ServiceExt;

/// Envia conteúdo, com a operação no cabeçalho.
async fn put(browser: &Browser, place: &str, op: Value, body: Vec<u8>) -> Reply {
    let mut request = browser.request(Method::PUT, &format!("/api/files/{place}/content"), None);
    request.headers_mut().insert("x-proxhaven-op", op.to_string().parse().unwrap());
    *request.body_mut() = Body::from(body);
    let response = browser.app.clone().oneshot(request).await.unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    Reply { status, headers, body: serde_json::from_slice(&bytes).unwrap_or(Value::Null) }
}

fn audit(fx: &Fixture) -> Vec<(String, String, String)> {
    let db = rusqlite::Connection::open(fx.dir.path().join("data/proxhaven.db")).unwrap();
    let mut query = db.prepare("SELECT action, target, result FROM audit ORDER BY id").unwrap();
    query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(Result::unwrap).collect()
}

#[tokio::test]
async fn files_are_edited_sent_and_downloaded() {
    let fx = start().await;
    let mut browser = fx.login_totp("root", "pam").await;
    let dir = fx.dir.path().join("area");
    std::fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap().to_str().unwrap().to_owned();

    let path = format!("{dir}/a b.txt");
    let saved = put(&browser, "host", json!({ "op": "write", "path": path, "version": null }), b"oi".to_vec()).await;
    assert_eq!((saved.status, &saved.body["type"]), (StatusCode::OK, &json!("saved")), "{saved:?}");
    let part = vec![7; 8 * 1024 * 1024];
    let size = part.len() as u64;
    let upload = json!({ "op": "upload", "dir": dir, "name": "x.bin", "upload": "0".repeat(32), "offset": 0, "size": size, "replace": false });
    let sent = put(&browser, "host", upload.clone(), part).await;
    assert_eq!(sent.body, json!({ "type": "uploaded", "received": size, "done": true }));
    assert_eq!(put(&browser, "host", upload, vec![0; 9 * 1024 * 1024]).await.status, StatusCode::PAYLOAD_TOO_LARGE);

    let listed = browser.post("/api/files/host", json!({ "op": "list", "path": dir })).await;
    assert_eq!(listed.body["entries"].as_array().unwrap().len(), 2);
    let missing = browser.post("/api/files/host", json!({ "op": "read", "path": format!("{dir}/nada") })).await;
    assert_eq!((missing.status, missing.code()), (StatusCode::NOT_FOUND, "files.not_found"));

    let ready = browser.post("/api/files/host/download", json!({ "path": path })).await;
    let url = format!("/api/download/{}", ready.body["id"].as_str().unwrap());
    assert_eq!(fx.login_totp("root", "pam").await.get(&url).await.status, StatusCode::NOT_FOUND, "é de outra sessão");
    let response = browser.app.clone().oneshot(browser.request(Method::GET, &url, None)).await.unwrap();
    assert_eq!(response.headers()[header::CONTENT_DISPOSITION], "attachment; filename*=UTF-8''a%20b.txt");
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/octet-stream");
    assert_eq!(to_bytes(response.into_body(), 1000).await.unwrap().as_ref(), b"oi");
    assert_eq!(browser.get(&url).await.status, StatusCode::NOT_FOUND, "vale uma vez");

    let log = audit(&fx);
    let row = |action: &str, path: &str, result: &str| (action.into(), format!("host:{path}"), result.into());
    assert!(log.contains(&row("files.write", &path, "ok")), "{log:?}");
    assert!(log.contains(&row("files.read", &format!("{dir}/nada"), "files.not_found")));
    assert!(log.contains(&row("files.download", &path, "ok")));
}

#[tokio::test]
async fn content_operations_only_go_by_their_own_route() {
    let fx = start().await;
    let mut browser = fx.login_totp("root", "pam").await;
    let write = json!({ "op": "write", "path": "/tmp/x", "version": null });
    assert_eq!(browser.post("/api/files/host", write).await.code(), "request.invalid");
    let trash = json!({ "op": "trash", "path": "/tmp/x" });
    assert_eq!(put(&browser, "host", trash, Vec::new()).await.code(), "request.invalid");
    assert_eq!(fx.tools.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn server_areas_are_only_for_root() {
    let fx = start().await;
    let mut browser = fx.login_totp("totp", "pve").await;
    for (path, body) in [
        ("/api/files/host", json!({ "op": "list", "path": "/" })),
        ("/api/files/host/download", json!({ "path": "/etc/shadow" })),
        ("/api/host-network", json!({ "op": "show" })),
    ] {
        assert_eq!(browser.post(path, body).await.code(), "tools.root_only", "{path}");
    }
    assert_eq!(fx.tools.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn docker_is_read_freely_and_changed_after_unlocking() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    assert_eq!(browser.post("/api/docker/201", json!({ "op": "show" })).await.status, StatusCode::OK);
    assert_eq!(browser.get("/api/usage/201").await.body, json!({ "disks": [], "interfaces": [] }));
    assert_eq!(browser.post("/api/docker/201", json!({ "op": "prune" })).await.code(), "auth.locked");
    let mut browser = fx.login_totp("totp", "pve").await;
    let stop = json!({ "op": "stop", "id": "0123456789ab" });
    assert_eq!(browser.post("/api/docker/201", stop).await.status, StatusCode::OK);
    let calls = fx.tools.lock().unwrap().clone();
    assert_eq!(
        calls,
        [
            ToolOp::Docker { vmid: 201, op: DockerOp::Show },
            ToolOp::Usage { place: Place::Guest(201) },
            ToolOp::Docker { vmid: 201, op: DockerOp::Stop { id: "0123456789ab".into() } },
        ]
    );
    assert!(audit(&fx).contains(&("docker.stop".into(), "201:0123456789ab".into(), "ok".into())));
}

#[tokio::test]
async fn a_network_refusal_says_why() {
    let fx = start().await;
    let mut browser = fx.login_totp("root", "pam").await;
    let reply = browser.post("/api/host-network", json!({ "op": "confirm" })).await;
    assert_eq!((reply.code(), &reply.body["detail"]), ("hostnet.invalid", &json!("gateway")));
    assert_eq!(fx.tools.lock().unwrap().clone(), [ToolOp::HostNet { op: HostNetOp::Confirm }]);
    assert!(audit(&fx).contains(&("hostnet.confirm".into(), String::new(), "hostnet.invalid".into())));
}

#[tokio::test]
async fn says_when_the_service_is_not_running() {
    let fx = start().await;
    std::fs::remove_file(fx.dir.path().join("tools.sock")).unwrap();
    let mut browser = fx.login("admin").await;
    let reply = browser.get("/api/usage/201").await;
    assert_eq!((reply.status, reply.code()), (StatusCode::SERVICE_UNAVAILABLE, "tools.offline"));
}

#[test]
fn file_operations_keep_their_wire_names() {
    let op: FileOp = serde_json::from_value(json!({ "op": "create_folder", "path": "/a" })).unwrap();
    assert_eq!(op, FileOp::CreateFolder { path: "/a".into() });
    assert!(serde_json::from_value::<FileOp>(json!({ "op": "list", "path": "/", "extra": 1 })).is_err());
}

#[tokio::test]
async fn only_root_installs_an_update_and_it_is_recorded() {
    let fx = start().await;
    let update = json!({ "version": "1.2.3" });
    let mut browser = fx.login("admin").await;
    let seen = browser.get("/api/updates").await;
    assert_eq!((seen.status, &seen.body["current"]), (StatusCode::OK, &json!("1.0.0")));
    assert_eq!(browser.post("/api/updates", update.clone()).await.code(), "auth.locked");
    let mut browser = fx.login_totp("totp", "pve").await;
    assert_eq!(browser.post("/api/updates", update.clone()).await.code(), "tools.root_only");
    let mut browser = fx.login_totp("root", "pam").await;
    assert_eq!(browser.post("/api/updates", update).await.status, StatusCode::OK);
    let calls = fx.tools.lock().unwrap().clone();
    assert_eq!(calls, [ToolOp::Updates, ToolOp::Update { version: "1.2.3".into() }]);
    assert_eq!(audit(&fx), [("update.install".into(), "1.2.3".into(), "ok".into())]);
}

#[tokio::test]
async fn the_check_for_updates_can_be_turned_off() {
    let fx = start_config(None, |config| config.check_updates = false).await;
    let mut browser = fx.login_totp("root", "pam").await;
    assert_eq!(browser.get("/api/auth/me").await.body["capabilities"]["updates"], json!(false));
    assert_eq!(browser.get("/api/updates").await.status, StatusCode::NOT_FOUND);
    assert_eq!(browser.post("/api/updates", json!({ "version": "1.2.3" })).await.status, StatusCode::NOT_FOUND);
    assert_eq!(fx.tools.lock().unwrap().len(), 0);
}
