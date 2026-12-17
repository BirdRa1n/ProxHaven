use std::path::PathBuf;

use legacy::{Count, Entity, Issue, KnownGuest, LegacyData, LegacyError, Proto, parse_nat, read, report, snapshot};
use rusqlite::Connection;
use tempfile::TempDir;

const SCHEMA: &str = include_str!("fixtures/schema_v2.sql");
const DATA: &str = include_str!("fixtures/data.sql");

fn database(extra: &str) -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(&format!("{SCHEMA}{DATA}{extra}")).unwrap();
    (dir, path)
}

fn load(extra: &str) -> LegacyData {
    let (_dir, path) = database(extra);
    read(&path).unwrap()
}

fn guests() -> Vec<KnownGuest> {
    (201..=206)
        .map(|vmid| KnownGuest { vmid, name: format!("ct-{vmid}"), ip: (vmid == 201).then(|| "192.0.2.21".to_owned()) })
        .collect()
}

fn issues(extra: &str, nat: &str) -> Vec<Issue> {
    let mut data = load(extra);
    data.host_rules = parse_nat(nat);
    report(&data, &guests()).issues
}

#[test]
fn counts_match() {
    let result = report(&load(""), &guests());
    let all = |n| Count { total: n, ready: n };
    let expected = [
        (Entity::Vps, all(2)),
        (Entity::Rules, all(17)),
        (Entity::Guests, all(6)),
        (Entity::Tunnels, all(5)),
        (Entity::Routes, all(8)),
        (Entity::Credentials, all(1)),
        (Entity::Sites, all(0)),
    ];
    assert_eq!(result.counts, expected.into());
    assert_eq!(result.issues, []);
}

#[test]
fn disabled_rule_still_on_host() {
    let nat = "-A PREROUTING -i wg0 -p tcp -m tcp --dport 20012 -j DNAT --to-destination 192.0.2.21:20012";
    assert_eq!(issues("", nat), [Issue::DisabledButActiveOnHost { port: 20012, protocol: Proto::Tcp }]);
    let udp = nat.replace("tcp", "udp");
    assert_eq!(
        issues("", &udp),
        [Issue::HostRuleWithoutRecord { port: 20012, protocol: Proto::Udp, target: "192.0.2.21:20012".into() }],
        "protocolo diferente não é a mesma regra"
    );
}

#[test]
fn port_in_use_by_an_enabled_rule_is_not_leftover() {
    let extra = "INSERT INTO port_rules (port, vps_id, vmid, protocol, target_ip, enabled) VALUES (20012, 2, 201, 'tcp', '192.0.2.21', 1);";
    let nat = "-A WGM-PRE -i wg1 -p tcp -m tcp --dport 20012 -j DNAT --to-destination 192.0.2.21:20012";
    assert_eq!(issues(extra, nat), []);
}

#[test]
fn both_protocol_matches_tcp_and_udp() {
    let extra = "INSERT INTO port_rules (port, lxc_id, protocol, target_ip, enabled) VALUES (7000, 1, 'both', '192.0.2.21', 0);";
    let nat = "-A PREROUTING -p tcp -m tcp --dport 7000 -j DNAT --to-destination 192.0.2.21:7000\n\
               -A PREROUTING -p udp -m udp --dport 7000 -j DNAT --to-destination 192.0.2.21:7000";
    assert_eq!(
        issues(extra, nat),
        [
            Issue::DisabledButActiveOnHost { port: 7000, protocol: Proto::Tcp },
            Issue::DisabledButActiveOnHost { port: 7000, protocol: Proto::Udp },
        ]
    );
}

#[test]
fn host_rule_without_record() {
    let nat = "-A PREROUTING -p tcp -m tcp --dport 443 -j DNAT --to-destination 192.0.2.99:443";
    assert_eq!(
        issues("", nat),
        [Issue::HostRuleWithoutRecord { port: 443, protocol: Proto::Tcp, target: "192.0.2.99:443".into() }]
    );
}

#[test]
fn unknown_target() {
    let rule = |ip, vmid| {
        format!(
            "INSERT INTO port_rules (port, vmid, protocol, target_ip, enabled) VALUES (8010, {vmid}, 'tcp', '{ip}', 1);"
        )
    };
    let expected = [Issue::UnknownTarget { port: 8010, target: "10.10.0.5".into() }];
    assert_eq!(issues(&rule("10.10.0.5", "NULL"), ""), expected);
    assert_eq!(issues(&rule("10.10.0.5", "999"), ""), expected, "máquina que não existe mais");
    assert_eq!(issues(&rule("10.10.0.3", "NULL"), ""), [], "endereço do container na VPN");
    assert_eq!(issues(&rule("192.0.2.21", "NULL"), ""), [], "endereço atual de uma máquina");
    assert_eq!(issues(&rule("10.10.0.5", "202"), ""), [], "máquina informada na regra");
}

#[test]
fn tunnel_without_guest() {
    let extra = "INSERT INTO cf_tunnels (name, token, account_id, api_token) VALUES ('solto', 'x', 'c', 'y');";
    assert_eq!(issues(extra, ""), [Issue::TunnelWithoutGuest { name: "solto".into() }]);
}

#[test]
fn guest_missing() {
    let extra = "INSERT INTO lxc (vmid, name) VALUES (299, 'removido');";
    assert_eq!(issues(extra, ""), [Issue::GuestMissing { vmid: 299, name: "removido".into() }]);
}

#[test]
fn missing_secret_is_not_ready() {
    let mut data = load("UPDATE api_credentials SET api_token = '';");
    let result = report(&data, &guests());
    assert_eq!(result.issues, [Issue::MissingSecret { entity: Entity::Credentials, name: "conta".into() }]);
    assert_eq!(result.counts[&Entity::Credentials], Count { total: 1, ready: 0 });
    data.credentials.clear();
    assert_eq!(report(&data, &guests()).issues, []);
}

#[test]
fn parses_ranges_and_marks_managed_rules() {
    let nat = "*nat\n:PREROUTING ACCEPT [0:0]\n\
               -A WGM-PRE -i wg0 -p tcp -m tcp --dport 80 -m comment --comment wgm:3 -j DNAT --to-destination 192.0.2.1:80\n\
               -A PREROUTING -p udp -m multiport --dports 53,8010:8012 -j DNAT --to-destination 192.0.2.2\n\
               -A POSTROUTING -o wg0 -j MASQUERADE\nCOMMIT\n";
    let rules = parse_nat(nat);
    let seen: Vec<_> = rules.iter().map(|r| (r.port, r.port_end, r.protocol, r.target.as_str(), r.managed)).collect();
    assert_eq!(
        seen,
        [
            (80, 80, Proto::Tcp, "192.0.2.1:80", true),
            (53, 53, Proto::Udp, "192.0.2.2", false),
            (8010, 8012, Proto::Udp, "192.0.2.2", false),
        ]
    );
}

#[test]
fn source_is_untouched() {
    let (dir, path) = database("");
    let before = std::fs::read(&path).unwrap();
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN; SELECT count(*) FROM vps;").unwrap();
    let copy = dir.path().join("copia.db");
    snapshot(&path, &copy).unwrap();
    assert_eq!(read(&copy).unwrap().rules.len(), 17);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let files = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(files, 2, "nenhum arquivo auxiliar ao lado do original");
}

#[test]
fn missing_database_is_not_created() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("data.db");
    assert!(matches!(snapshot(&missing, &dir.path().join("copia.db")), Err(LegacyError::NotFound)));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn unknown_schema_is_refused() {
    let (_dir, path) = database("ALTER TABLE port_rules DROP COLUMN mode;");
    assert!(matches!(read(&path), Err(LegacyError::UnsupportedSchema)));
    let (_dir, path) = database("DROP TABLE sites;");
    assert!(matches!(read(&path), Err(LegacyError::UnsupportedSchema)));
}

#[test]
fn secrets_never_leave() {
    let json = serde_json::to_string(&load("")).unwrap();
    assert!(json.contains("tunel-1") && !json.contains("SENTINELA"), "{json}");
}
