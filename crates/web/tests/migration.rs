mod common;

use axum::http::StatusCode;
use common::{start, start_with};
use serde_json::json;

const SCHEMA: &str = include_str!("../../legacy/tests/fixtures/schema_v2.sql");
const DATA: &str = include_str!("../../legacy/tests/fixtures/data.sql");

#[tokio::test]
async fn report_compares_with_proxmox_and_host() {
    let fx = start_with(Some(&format!("{SCHEMA}{DATA}"))).await;
    let body = fx.login("admin").await.get("/api/migration").await.body;
    assert_eq!(body["counts"]["rules"]["total"], 17);
    assert_eq!(body["counts"]["guests"], json!({ "total": 6, "ready": 2 }), "só 201 e 202 existem no simulador");
    let issues = body["issues"].as_array().unwrap();
    assert!(issues.contains(
        &json!({ "code": "host_rule_without_record", "port": 443, "protocol": "tcp", "target": "192.0.2.99:443" })
    ));
    assert!(issues.contains(&json!({ "code": "guest_missing", "vmid": 203, "name": "fila" })));
}

#[tokio::test]
async fn missing_wg_manager_has_its_own_code() {
    let fx = start().await;
    let reply = fx.login("admin").await.get("/api/migration").await;
    assert_eq!((reply.status, reply.code()), (StatusCode::NOT_FOUND, "migration.not_installed"));
}

#[tokio::test]
async fn unknown_schema_has_its_own_code() {
    let fx = start_with(Some("CREATE TABLE outra (id INTEGER);")).await;
    let reply = fx.login("admin").await.get("/api/migration").await;
    assert_eq!((reply.status, reply.code()), (StatusCode::CONFLICT, "migration.unsupported"));
}
