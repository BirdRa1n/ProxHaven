mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::{Fixture, start};
use protocol::{HelperError, Response};
use rusqlite::Connection;

const SCHEMA: &str = include_str!("../../legacy/tests/fixtures/schema_v2.sql");
const DATA: &str = include_str!("../../legacy/tests/fixtures/data.sql");
const NAT: &str = "-A PREROUTING -p tcp -m tcp --dport 443 -j DNAT --to-destination 192.0.2.99:443";

fn create_database(path: &Path, sql: &str) {
    Connection::open(path).unwrap().execute_batch(sql).unwrap();
}

fn script(dir: &Path, body: &str) -> Vec<String> {
    let path = dir.join("nat.sh");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    vec![path.to_str().unwrap().into()]
}

fn leftovers(fx: &Fixture) -> usize {
    std::fs::read_dir(fx.dir.path().join("work")).unwrap().count()
}

fn error(code: HelperError) -> Response {
    Response::Error { code }
}

#[tokio::test]
async fn returns_data_and_host_rules() {
    let fx = start(|c| {
        create_database(&c.legacy_db, &format!("{SCHEMA}{DATA}"));
        c.nat_command = script(c.legacy_db.parent().unwrap(), &format!("echo '{NAT}'"));
    })
    .await;
    let Response::Legacy(data) = fx.legacy("admin").await else { panic!("esperava os dados") };
    assert_eq!((data.vps.len(), data.rules.len(), data.host_rules.len()), (2, 17, 1));
    assert_eq!((data.host_rules[0].port, data.host_rules[0].managed), (443, false));
    assert_eq!(leftovers(&fx), 0);
}

#[tokio::test]
async fn missing_install_is_not_an_error() {
    let fx = start(|_| {}).await;
    assert_eq!(fx.legacy("admin").await, error(HelperError::NotInstalled));
    assert_eq!(leftovers(&fx), 0);
}

#[tokio::test]
async fn unreadable_install_is_not_reported_as_missing() {
    use std::os::unix::fs::PermissionsExt;
    let fx = start(|c| {
        let dir = c.legacy_db.parent().unwrap().join("fechada");
        std::fs::create_dir(&dir).unwrap();
        c.legacy_db = dir.join("data.db");
        create_database(&c.legacy_db, &format!("{SCHEMA}{DATA}"));
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    })
    .await;
    let reply = fx.legacy("admin").await;
    std::fs::set_permissions(fx.dir.path().join("fechada"), std::fs::Permissions::from_mode(0o700)).unwrap();
    // Na CI os testes rodam como root, que lê qualquer pasta.
    assert!(matches!(reply, Response::Legacy(_)) || reply == error(HelperError::Internal), "{reply:?}");
}

#[tokio::test]
async fn snapshot_is_removed() {
    let fx = start(|c| create_database(&c.legacy_db, "CREATE TABLE outra (id INTEGER);")).await;
    assert_eq!(fx.legacy("admin").await, error(HelperError::UnsupportedSchema));
    assert_eq!(leftovers(&fx), 0);
}

#[tokio::test]
async fn failing_nat_command_is_reported() {
    let fx = start(|c| {
        create_database(&c.legacy_db, &format!("{SCHEMA}{DATA}"));
        c.nat_command = vec!["/usr/bin/false".into()];
    })
    .await;
    assert_eq!(fx.legacy("admin").await, error(HelperError::Internal), "melhor falhar do que omitir regras");
}

#[tokio::test]
async fn nothing_is_read_without_permission() {
    let fx = start(|c| {
        create_database(&c.legacy_db, &format!("{SCHEMA}{DATA}"));
        let dir = c.legacy_db.parent().unwrap();
        c.nat_command = script(dir, &format!("touch '{}/executado'", dir.display()));
    })
    .await;
    assert_eq!(fx.legacy("viewer").await, error(HelperError::Forbidden));
    assert!(!fx.dir.path().join("executado").exists());
}
