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
        .map(|vmid| KnownGuest {
            vmid,
            name: format!("ct-{vmid}"),
            ip: (vmid == 201).then(|| "192.0.2.21".to_owned()),
            wg_ips: if vmid == 206 { vec!["10.20.0.6".to_owned()] } else { Vec::new() },
        })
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
fn known_wireguard_address_is_not_unknown() {
    let extra = "INSERT INTO port_rules (port, protocol, target_ip, enabled) VALUES (8010, 'tcp', '10.20.0.6', 1);";
    assert_eq!(issues(extra, ""), []);
}

#[test]
fn address_linked_by_another_rule_is_not_unknown() {
    let pair = |vmid| {
        format!(
            "INSERT INTO port_rules (port, vmid, protocol, target_ip, enabled) VALUES
               (8010, {vmid}, 'tcp', '10.10.0.5', 0), (8011, NULL, 'udp', '10.10.0.5', 1);"
        )
    };
    assert_eq!(issues(&pair(202), ""), []);
    let unknown = |port| Issue::UnknownTarget { port, target: "10.10.0.5".into() };
    assert_eq!(issues(&pair(999), ""), [unknown(8010), unknown(8011)], "a máquina da outra regra não existe mais");
}

fn different(port: u16, registered: &str, active: &str) -> Issue {
    let (registered, active) = (registered.into(), active.into());
    Issue::HostRuleDifferentTarget { port, protocol: Proto::Tcp, registered, active }
}

#[test]
fn host_rule_with_another_target() {
    let nat = |port, target| format!("-A PREROUTING -p tcp -m tcp --dport {port} -j DNAT --to-destination {target}\n");
    let found = issues("", &nat("20001", "192.0.2.99:20001"));
    assert_eq!(found, [different(20001, "192.0.2.21:20001", "192.0.2.99:20001")], "outro endereço");
    let found = issues("", &nat("20001", "192.0.2.21:80"));
    assert_eq!(found, [different(20001, "192.0.2.21:20001", "192.0.2.21:80")], "outra porta de destino");
    let found = issues("", &nat("20012", "192.0.2.99:20012"));
    assert_eq!(found, [different(20012, "192.0.2.21:20012", "192.0.2.99:20012")], "não é sobra da regra desativada");
    let twice = nat("20001", "192.0.2.99:20001").repeat(2);
    assert_eq!(issues("", &twice).len(), 1, "regra repetida no servidor");

    assert_eq!(issues("", &nat("20001", "192.0.2.21")), [], "sem porta, mantém a original");
    assert_eq!(issues("", &nat("20001:20003", "192.0.2.21:20001-20003")), [], "faixa");
    let found = issues("", &nat("20001:20002", "192.0.2.21:20002"));
    assert_eq!(found, [different(20001, "192.0.2.21:20001", "192.0.2.21:20002")], "só a porta que difere");
}

#[test]
fn leftover_with_the_port_taken_by_another_target() {
    let extra = "INSERT INTO port_rules (port, vps_id, vmid, protocol, target_ip, enabled) VALUES (20012, 2, 202, 'tcp', '192.0.2.22', 1);";
    let nat = "-A WGM-PRE -p tcp -m tcp --dport 20012 -j DNAT --to-destination 192.0.2.22:20012\n\
               -A PREROUTING -p tcp -m tcp --dport 20012 -j DNAT --to-destination 192.0.2.21:20012";
    assert_eq!(issues(extra, nat), [Issue::DisabledButActiveOnHost { port: 20012, protocol: Proto::Tcp }]);
}

#[test]
fn rule_without_target_is_not_compared() {
    let extra = "INSERT INTO port_rules (port, lxc_id, protocol, enabled) VALUES (7000, 1, 'tcp', 1);";
    let nat = "-A PREROUTING -p tcp -m tcp --dport 7000 -j DNAT --to-destination 192.0.2.99:7000";
    assert_eq!(issues(extra, nat), []);
}

#[test]
fn route_without_tunnel() {
    let extra = "PRAGMA foreign_keys = OFF;
        INSERT INTO cf_routes (tunnel_id, public_url, service) VALUES (99, 'solta.example.com', 'http://x');";
    assert_eq!(issues(extra, ""), [Issue::RouteWithoutTunnel { url: "solta.example.com".into() }]);
}

#[test]
fn new_issues_follow_the_wire_format() {
    let json = |issue: Issue| serde_json::to_value(issue).unwrap();
    assert_eq!(
        json(different(80, "192.0.2.1:80", "192.0.2.2:80")),
        serde_json::json!({
            "code": "host_rule_different_target", "port": 80, "protocol": "tcp",
            "registered": "192.0.2.1:80", "active": "192.0.2.2:80"
        })
    );
    assert_eq!(
        json(Issue::RouteWithoutTunnel { url: "a.example.com".into() }),
        serde_json::json!({ "code": "route_without_tunnel", "url": "a.example.com" })
    );
}

#[test]
fn rule_without_state_is_off_like_in_the_wg_manager() {
    assert!(!load("UPDATE port_rules SET enabled = NULL WHERE id = 1;").rules[0].enabled);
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
