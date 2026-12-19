mod common;

use std::time::Duration;

use axum::http::StatusCode;
use common::{Browser, Fixture, start};
use serde_json::json;

const WEB: &str = "/api/guests/pve/lxc/201";

async fn power(browser: &mut Browser, action: &str) -> common::Reply {
    browser.post(&format!("{WEB}/power"), json!({ "action": action })).await
}

fn audit(fx: &Fixture) -> Vec<(String, String, String, String)> {
    let db = rusqlite::Connection::open(fx.dir.path().join("data/proxhaven.db")).unwrap();
    let mut rows = db.prepare("SELECT userid, action, target, result FROM audit ORDER BY id").unwrap();
    rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().map(Result::unwrap).collect()
}

async fn eventually(check: impl Fn() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("condição não atingida em 2 s");
}

#[tokio::test]
async fn guest_page_has_detail_and_permissions() {
    let fx = start().await;
    let body = fx.login("admin").await.get(WEB).await.body;
    assert_eq!((&body["guest"]["name"], &body["detail"]["ip"]), (&json!("web-demo"), &json!("192.0.2.21")));
    assert_eq!(body["can"], json!({ "power": true, "console": true }));
    let viewer = fx.login("viewer").await.get(WEB).await.body;
    assert_eq!(viewer["can"], json!({ "power": false, "console": false }));
}

#[tokio::test]
async fn histories_are_served() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    for path in ["/api/nodes/pve/history", "/api/guests/pve/lxc/201/history"] {
        let reply = browser.get(path).await;
        assert_eq!(reply.body.as_array().unwrap().len(), 288, "{path}");
        assert!(reply.body[140]["cpu"].is_null());
    }
    let week = browser.get("/api/guests/pve/lxc/201/history?range=week").await.body;
    let step = week[1]["time"].as_i64().unwrap() - week[0]["time"].as_i64().unwrap();
    assert_eq!(step, 5 * 7 * 60, "uma semana em 288 pontos");
    fx.mock.clear_calls();
    for path in ["/api/nodes/pve/history?range=year", "/api/guests/pve/lxc/201/history?range="] {
        let reply = browser.get(path).await;
        assert_eq!((reply.status, reply.code()), (StatusCode::UNPROCESSABLE_ENTITY, "request.invalid"), "{path}");
    }
    assert!(fx.mock.calls().is_empty(), "{:?}", fx.mock.calls());
}

#[tokio::test]
async fn removed_guest_is_404() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.mock.state().guests.remove(&201);
    for path in [WEB.to_owned(), format!("{WEB}/history")] {
        let reply = browser.get(&path).await;
        assert_eq!((reply.status, reply.code()), (StatusCode::NOT_FOUND, "guest.not_found"), "{path}");
    }
    let action = power(&mut browser, "start").await;
    assert_eq!(action.code(), "guest.not_found");
}

#[tokio::test]
async fn invalid_paths_never_reach_proxmox() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.mock.clear_calls();
    for path in [
        "/api/guests/../lxc/201",
        "/api/guests/%2E%2E/lxc/201",
        "/api/guests/pve/outro/201",
        "/api/guests/pve/lxc/x",
        "/api/nodes/a%2Fb/history",
        "/api/tasks/nada",
        "/api/tasks/nada/log",
        "/api/nodes/a%2Fb/tasks",
    ] {
        let reply = browser.get(path).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }
    assert!(fx.mock.calls().is_empty(), "{:?}", fx.mock.calls());
}

#[tokio::test]
async fn viewer_cannot_power() {
    let fx = start().await;
    let reply = power(&mut fx.login("viewer").await, "stop").await;
    assert_eq!((reply.status, reply.code()), (StatusCode::FORBIDDEN, "pve.forbidden"));
    assert_eq!(audit(&fx), [("viewer@pve".into(), "stop".into(), "pve/lxc/201".into(), "pve.forbidden".into())]);
    assert!(fx.mock.state().guests[&201].running);
}

#[tokio::test]
async fn double_shutdown_runs_once() {
    let fx = start().await;
    fx.mock.state().task_polls = 10;
    let browser = fx.login("admin").await;
    let (mut first, mut second) = (browser.clone(), browser.clone());
    let (a, b) = tokio::join!(power(&mut first, "shutdown"), power(&mut second, "shutdown"));
    let (done, busy) = if a.status == StatusCode::OK { (a, b) } else { (b, a) };
    assert_eq!((done.status, busy.status, busy.code()), (StatusCode::OK, StatusCode::CONFLICT, "task.busy"));
    assert_eq!(fx.mock.count("POST /nodes/pve/lxc/201/status/shutdown"), 1);
}

#[tokio::test]
async fn force_stop_interrupts_a_stuck_shutdown() {
    let fx = start().await;
    fx.mock.state().task_polls = 1000;
    let mut browser = fx.login("admin").await;
    assert_eq!(power(&mut browser, "shutdown").await.status, StatusCode::OK);
    assert_eq!(power(&mut browser, "start").await.code(), "task.busy");
    assert_eq!(power(&mut browser, "stop").await.status, StatusCode::OK);
    assert_eq!(power(&mut browser, "stop").await.code(), "task.busy");
}

#[tokio::test]
async fn guest_is_free_after_the_task() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    let task = power(&mut browser, "shutdown").await.body["task"].as_str().unwrap().to_owned();
    eventually(|| !fx.mock.state().guests[&201].running).await;
    let status = browser.get(&format!("/api/tasks/{task}")).await.body;
    assert_eq!(status, json!({ "running": false, "ok": true, "message": null }));
    eventually(|| audit(&fx)[0].3 == "ok").await;
    assert_eq!(power(&mut browser, "start").await.status, StatusCode::OK);
}

#[tokio::test]
async fn recent_tasks_and_their_log() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    let task = power(&mut browser, "shutdown").await.body["task"].as_str().unwrap().to_owned();
    let list = browser.get("/api/nodes/pve/tasks").await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!((&list.body[0]["id"], &list.body[0]["type"]), (&json!(task), &json!("lxcshutdown")));
    assert_eq!(
        (&list.body[1]["type"], &list.body[1]["target"], &list.body[1]["ok"]),
        (&json!("vzdump"), &json!("201"), &json!(true))
    );
    let backup = list.body[1]["id"].as_str().unwrap().to_owned();
    let log = browser.get(&format!("/api/tasks/{backup}/log?start=5")).await.body;
    assert_eq!(log, json!([{ "n": 6, "t": "INFO: Finished Backup of VM 201 (00:00:05)" }, { "n": 7, "t": "TASK OK" }]));
    let invalid = browser.get(&format!("/api/tasks/{backup}/log?start=-1")).await;
    assert_eq!((invalid.status, invalid.code()), (StatusCode::UNPROCESSABLE_ENTITY, "request.invalid"));
}

#[tokio::test]
async fn viewer_sees_only_own_tasks() {
    let fx = start().await;
    let list = fx.login("viewer").await.get("/api/nodes/pve/tasks").await;
    assert_eq!((list.status, list.body), (StatusCode::OK, json!([])));
}

#[tokio::test]
async fn audit_records_result() {
    let fx = start().await;
    fx.mock.state().task_error = Some("CT is locked (backup)".into());
    let mut browser = fx.login("admin").await;
    power(&mut browser, "reboot").await;
    browser.post("/api/auth/logout", json!({})).await;
    eventually(|| audit(&fx).first().is_some_and(|row| row.3 == "CT is locked (backup)")).await;
    assert_eq!(audit(&fx)[0].0, "admin@pve");
}

#[tokio::test]
async fn unknown_action_is_refused() {
    let fx = start().await;
    let reply = power(&mut fx.login("admin").await, "destroy").await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(fx.mock.calls().iter().all(|c| !c.contains("/status/")));
}
