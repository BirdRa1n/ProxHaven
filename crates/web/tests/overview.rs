mod common;

use axum::http::{Method, StatusCode};
use common::{Browser, Fixture, start, start_with};
use pve_mock::MockStorage;
use serde_json::{Value, json};

const SCHEMA: &str = include_str!("../../legacy/tests/fixtures/schema_v2.sql");
const DATA: &str = include_str!("../../legacy/tests/fixtures/data.sql");

async fn alerts(fx: &Fixture, browser: &mut Browser) -> Vec<(String, String)> {
    fx.state.clock().advance(std::time::Duration::from_secs(61));
    let body = browser.get("/api/overview").await.body;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    body["alerts"].as_array().unwrap().iter().map(|a| (text(&a["code"]), text(&a["subject"]))).collect()
}

fn alert(code: &str, subject: &str) -> (String, String) {
    (code.into(), subject.into())
}

#[tokio::test]
async fn new_address_appears_soon_after_start() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    let address =
        async |browser: &mut common::Browser| browser.get("/api/overview").await.body["guests"][2]["ip"].clone();
    assert_eq!(address(&mut browser).await, serde_json::Value::Null, "o agente ainda não respondeu");
    fx.mock.state().guests.get_mut(&301).unwrap().agent = true;
    fx.state.clock().advance(std::time::Duration::from_secs(11));
    assert_eq!(address(&mut browser).await, "192.0.2.31");
}

#[tokio::test]
async fn overview_has_everything_for_the_home_page() {
    let fx = start().await;
    let reply = fx.login("admin").await.get("/api/overview").await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = reply.body;
    assert_eq!(body["nodes"][0]["name"], "pve");
    assert_eq!(body["storages"].as_array().unwrap().len(), 2);
    let web = &body["guests"][0];
    assert_eq!((&web["vmid"], &web["kind"], &web["ip"]), (&json!(201), &json!("lxc"), &json!("192.0.2.21")));
    assert_eq!((&web["onboot"], &web["running"]), (&json!(true), &json!(true)));
    assert!(body["external"].is_null(), "sem WG Manager instalado");
    assert!(body["at"].as_i64().unwrap() > 1_700_000_000_000);
}

#[tokio::test]
async fn disk_alert_starts_at_80() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.mock.state().storages = vec![MockStorage { name: "cheio".into(), used: 799, total: 1000 }];
    {
        let mut state = fx.mock.state();
        let guest = state.guests.get_mut(&201).unwrap();
        (guest.disk, guest.disk_max) = (799, 1000);
    }
    assert_eq!(alerts(&fx, &mut browser).await, []);
    fx.mock.state().storages[0].used = 800;
    fx.mock.state().guests.get_mut(&201).unwrap().disk = 800;
    assert_eq!(alerts(&fx, &mut browser).await, [alert("guest.disk_high", "web-demo"), alert("storage.high", "cheio")]);
}

#[tokio::test]
async fn unknown_disk_has_no_alert() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.mock.state().guests.get_mut(&301).unwrap().disk_max = 0;
    assert_eq!(alerts(&fx, &mut browser).await, []);
    let body = browser.get("/api/overview").await.body;
    assert!(body["guests"][2]["disk"].is_null());
}

#[tokio::test]
async fn empty_storage_does_not_panic() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.mock.state().storages = vec![MockStorage { name: "vazio".into(), used: 0, total: 0 }];
    assert_eq!(alerts(&fx, &mut browser).await, []);
}

#[tokio::test]
async fn should_run_alert() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.mock.state().guests.get_mut(&202).unwrap().onboot = true;
    assert_eq!(alerts(&fx, &mut browser).await, [alert("guest.should_run", "db-demo")]);
    fx.mock.state().guests.get_mut(&202).unwrap().template = true;
    assert_eq!(alerts(&fx, &mut browser).await, [], "modelos não precisam estar ligados");
}

#[tokio::test]
async fn admin_sees_external_access() {
    let fx = start_with(Some(&format!("{SCHEMA}{DATA}"))).await;
    let mut browser = fx.login("admin").await;
    let body = browser.get("/api/overview").await.body;
    let rules = body["external"]["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 17);
    assert_eq!(
        (&rules[0]["port"], &rules[0]["vmid"], &rules[0]["server"]),
        (&json!(20001), &json!(201), &json!("vps-a"))
    );
    let route = &body["external"]["routes"][0];
    assert_eq!((&route["url"], &route["vmid"]), (&json!("app1.example.com"), &json!(201)));
    let alert = body["alerts"].as_array().unwrap().iter().find(|a| a["code"] == "migration.issues").unwrap();
    assert!(alert["value"].as_f64().unwrap() >= 1.0);
    assert!(!body.to_string().contains("SENTINELA"));
}

#[tokio::test]
async fn viewer_gets_no_external_access() {
    let fx = start_with(Some(&format!("{SCHEMA}{DATA}"))).await;
    let mut browser = fx.login("viewer").await;
    let body = browser.get("/api/overview").await.body;
    assert!(body["external"].is_null());
    assert_eq!(body["guests"].as_array().unwrap().len(), 1);
    let denied = browser.get("/api/migration").await;
    assert_eq!((denied.status, denied.code()), (StatusCode::FORBIDDEN, "pve.forbidden"));
}

#[tokio::test]
async fn details_are_not_fetched_on_every_update() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    let configs = || fx.mock.calls().iter().filter(|c| c.contains("/config")).count();
    browser.get("/api/overview").await;
    assert_eq!(configs(), 3);
    browser.get("/api/overview").await;
    assert_eq!(configs(), 3);
}

#[tokio::test]
async fn language_preference_is_saved() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    let set = |language: &str| Some(json!({ "language": language }));
    assert_eq!(browser.send(Method::PUT, "/api/prefs", set("es")).await.status, StatusCode::NO_CONTENT);
    assert_eq!(fx.login("admin").await.get("/api/auth/me").await.body["language"], "es");
    let invalid = browser.send(Method::PUT, "/api/prefs", set("fr")).await;
    assert_eq!((invalid.status, invalid.code()), (StatusCode::UNPROCESSABLE_ENTITY, "request.invalid"));
}

/// Serviço root que responde à área de rede com `view` e recusa o resto.
fn network_answers(fx: &Fixture, view: protocol::network::NetworkView) {
    use protocol::{HelperError, MAX_REQUEST, Request, Response, read_frame, write_frame};
    let path = fx.dir.path().join("helper.sock");
    std::fs::remove_file(&path).unwrap();
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let body = read_frame(&mut stream, MAX_REQUEST).await.unwrap();
            let response = match serde_json::from_slice(&body).unwrap() {
                Request::Network { .. } => {
                    Response::Network(protocol::network::NetReply::View { view: Box::new(view.clone()) })
                }
                _ => Response::Error { code: HelperError::Forbidden },
            };
            write_frame(&mut stream, &response).await.unwrap();
        }
    });
}

#[tokio::test]
async fn after_the_takeover_outside_access_comes_from_proxhaven() {
    use protocol::network::*;
    let fx = start_with(Some(&format!("{SCHEMA}{DATA}"))).await;
    let mut browser = fx.login("admin").await;
    let forward = ForwardView {
        id: 4,
        vps: 1,
        port: network::PortNumber::new(8443).unwrap(),
        protocol: network::Protocol::Tcp,
        target: Target::Guest { vmid: 201 },
        target_port: network::PortNumber::new(443).unwrap(),
        path: network::Path::Direct,
        path_fixed: false,
        description: Some("Painel".into()),
        enabled: true,
        address: "10.10.0.5".parse().unwrap(),
        on_vps: Seen::Missing,
        on_host: None,
        reach: Reach::Untested,
    };
    let vps = VpsView {
        id: 1,
        name: "Nuvem".into(),
        host: "vps.example.com".to_owned().try_into().unwrap(),
        port: network::PortNumber::new(22).unwrap(),
        user: "root".to_owned().try_into().unwrap(),
        state: VpsState::NoAnswer,
        seen_host_key: None,
        address: None,
        gateway: None,
        public: None,
        checked_at: None,
        peers: vec![],
    };
    let route = RouteView {
        host: "app.example.com".into(),
        service: "http://192.0.2.21:80".into(),
        editable: None,
        outside: false,
        dns: DnsState::Ok,
        shadowed: false,
    };
    let tunnel = TunnelView {
        id: Some(2),
        account: 1,
        tunnel: "11111111-1111-4111-8111-111111111111".into(),
        name: "casa".into(),
        place: TunnelPlace::Guest { vmid: 201 },
        state: TunnelState::Down,
        routes: vec![route],
    };
    let takeover =
        TakeoverView { stage: Stage::Done { undo_until: 0 }, findings: vec![], places: vec![], changes_since: vec![] };
    let view = NetworkView {
        revision: 3,
        editable: true,
        vps: vec![vps],
        forwards: vec![forward],
        accounts: vec![],
        tunnels: vec![tunnel],
        issues: vec![
            NetIssue::RuleMissing { forward: 4 },
            NetIssue::VpsSilent { vps: 1 },
            NetIssue::TunnelDown { tunnel: 2 },
            NetIssue::AddressTaken { forward: 4, vmid: Some(301) },
            NetIssue::LegacyRunning,
        ],
        takeover,
    };
    network_answers(&fx, view);
    let mut found = alerts(&fx, &mut browser).await;
    found.sort();
    assert_eq!(
        found,
        [
            alert("network.address_taken", "8443/tcp"),
            alert("network.legacy_running", "WG Manager"),
            alert("network.rule_missing", "8443/tcp"),
            alert("network.tunnel_down", "casa"),
            alert("network.vps_silent", "Nuvem"),
        ]
    );
    let external = browser.get("/api/overview").await.body["external"].clone();
    assert_eq!(
        external["rules"],
        json!([{
            "port": 8443, "protocols": ["tcp"], "server": "Nuvem", "target": "10.10.0.5", "target_port": 443,
            "description": "Painel", "enabled": true, "vmid": 201
        }])
    );
    assert_eq!(
        external["routes"],
        json!([{ "url": "app.example.com", "service": "http://192.0.2.21:80", "tunnel": "casa", "vmid": 201 }])
    );
}
