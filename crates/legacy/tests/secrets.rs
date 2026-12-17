use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use legacy::{KeyError, LegacyError, LegacySetup, Mode, Proto, RuleSource, Secret, read_secrets, read_ssh_key};
use rusqlite::Connection;
use tempfile::TempDir;

const SCHEMA: &str = include_str!("fixtures/schema_v2.sql");
const DATA: &str = include_str!("fixtures/data.sql");

fn try_load(extra: &str) -> Result<LegacySetup, LegacyError> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.db");
    Connection::open(&path).unwrap().execute_batch(&format!("{SCHEMA}{DATA}{extra}")).unwrap();
    read_secrets(&path)
}

fn load(extra: &str) -> LegacySetup {
    try_load(extra).unwrap()
}

fn exposed(secret: &Option<Secret>) -> Option<&str> {
    secret.as_ref().map(Secret::expose)
}

#[test]
fn vps_comes_complete() {
    let vps = &load("").vps[0];
    assert_eq!((vps.id, vps.name.as_str(), vps.host.as_str()), (1, "vps-a", "203.0.113.10"));
    assert_eq!((vps.ssh_port, vps.ssh_user.as_str()), (2222, "admin"));
    assert_eq!(vps.ssh_key_path.as_deref(), Some("/opt/wg-proxy-manager/keys/vps_1.key"));
    assert_eq!(vps.ssh_host_key.as_deref(), Some("ssh-ed25519 AAAAFICTICIA"));
    assert_eq!((vps.wg_public_key.as_deref(), exposed(&vps.wg_private_key)), (Some("PUBLICA-A"), Some("SENTINELA-WG")));
    assert_eq!((vps.wg_address.as_deref(), vps.wg_listen_port), (Some("10.10.0.1/24"), 51821));
    assert_eq!((vps.wg_iface.as_str(), vps.pub_iface.as_str()), ("wg5", "eth0"));
    let gateway = (vps.gw_ip.as_deref(), vps.gw_iface.as_str(), vps.lan_iface.as_str());
    assert_eq!(gateway, (Some("10.10.0.2"), "wg0", "vmbr1"));
}

#[test]
fn blank_vps_fields_use_the_wg_manager_defaults() {
    let data = load("INSERT INTO vps (id, name, host, ssh_user, gw_ip) VALUES (3, 'vps-c', '203.0.113.30', '', '');");
    let vps = &data.vps[2];
    assert_eq!((vps.ssh_port, vps.ssh_user.as_str(), vps.wg_listen_port), (22, "root", 51820));
    let ifaces = [&vps.wg_iface, &vps.pub_iface, &vps.gw_iface, &vps.lan_iface];
    assert_eq!(ifaces, ["wg0", "ens3", "wg0", "vmbr0"]);
    assert!(vps.gw_ip.is_none() && vps.ssh_key_path.is_none() && vps.wg_private_key.is_none());
}

#[test]
fn guests_come_with_keys() {
    let guests = load("").guests;
    let web = &guests[0];
    assert_eq!((web.id, web.vmid, web.name.as_deref(), web.vps_id), (1, 201, Some("web"), Some(1)));
    assert_eq!(
        (web.wg_public_key.as_deref(), exposed(&web.wg_private_key)),
        (Some("PUBLICA-LXC"), Some("SENTINELA-LXC"))
    );
    assert_eq!(web.wg_address.as_deref(), Some("10.10.0.3/24"));
    assert!(guests[1].wg_private_key.is_none() && guests[1].vps_id.is_none());
}

#[test]
fn rules_keep_ids_mode_and_source() {
    let data = load(
        "INSERT INTO port_rules (id, vps_id, vmid, port, protocol, mode, target_ip, target_port, description, enabled, source)
           VALUES (40, 2, 202, 53, 'both', 'direct', '10.20.0.5', 5353, 'dns', 1, 'imported');
         INSERT INTO port_rules (id, port) VALUES (41, 8080);",
    );
    let first = &data.rules[0];
    assert_eq!((first.id, first.vps_id, first.guest_id, first.vmid), (1, Some(1), Some(1), None));
    assert_eq!((first.mode, first.source, first.enabled), (Mode::Host, RuleSource::Panel, true));
    assert!(!data.rules[11].enabled);
    let direct = &data.rules[17];
    assert_eq!((direct.id, direct.vps_id, direct.vmid, direct.port), (40, Some(2), Some(202), 53));
    assert_eq!((direct.mode, direct.source), (Mode::Direct, RuleSource::Imported));
    assert_eq!(direct.protocols, [Proto::Tcp, Proto::Udp]);
    assert_eq!((direct.target_ip.as_deref(), direct.target_port), (Some("10.20.0.5"), 5353));
    assert_eq!(direct.description.as_deref(), Some("dns"));
    let blank = &data.rules[18];
    assert_eq!((blank.id, blank.target_port, blank.enabled), (41, 8080, false), "sem estado, o WG Manager não aplica");
    assert_eq!((blank.mode, blank.source), (Mode::Direct, RuleSource::Panel), "como na atualização do WG Manager");
    assert_eq!(blank.protocols, [Proto::Tcp]);
}

#[test]
fn cloudflare_comes_complete() {
    let data =
        load("INSERT INTO sites (hostname, upstream_ip, upstream_port) VALUES ('a.example.com', '192.0.2.21', 80);");
    let tunnel = &data.tunnels[1];
    assert_eq!((tunnel.id, tunnel.guest_id, tunnel.name.as_str()), (2, Some(2), "tunel-2"));
    assert_eq!((tunnel.tunnel_id.as_deref(), tunnel.account_id.as_deref()), (Some("cf-2"), Some("SENTINELA-CONTA")));
    assert_eq!((exposed(&tunnel.token), exposed(&tunnel.api_token)), (Some("SENTINELA-TUNEL"), Some("SENTINELA-API")));
    assert_eq!(tunnel.credential_id, Some(1));
    let credential = &data.credentials[0];
    assert_eq!((credential.id, credential.name.as_str(), credential.provider.as_str()), (1, "conta", "cloudflare"));
    assert_eq!(credential.account_id.as_deref(), Some("SENTINELA-CONTA"));
    assert_eq!(exposed(&credential.api_token), Some("SENTINELA-API"));
    assert_eq!((data.routes.len(), data.routes[0].tunnel_id, data.sites), (8, 1, 1));
}

#[test]
fn debug_hides_every_secret() {
    let data = load("UPDATE cf_tunnels SET account_id = 'conta'; UPDATE api_credentials SET account_id = 'conta';");
    let text = format!("{data:?}");
    assert!(text.contains("***") && text.contains("tunel-1") && !text.contains("SENTINELA"), "{text}");
}

#[test]
fn every_optional_column_can_be_null() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(&format!("{SCHEMA}{DATA}")).unwrap();
    for table in ["vps", "lxc", "port_rules", "cf_tunnels", "cf_routes", "api_credentials", "sites"] {
        let sql = format!("SELECT name FROM pragma_table_info('{table}') WHERE \"notnull\" = 0 AND pk = 0");
        let columns: Vec<String> =
            db.prepare(&sql).unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        for column in columns {
            db.execute(&format!("UPDATE {table} SET \"{column}\" = NULL"), []).unwrap();
        }
    }
    let data = read_secrets(&path).unwrap();
    assert_eq!((data.vps.len(), data.guests.len(), data.rules.len(), data.tunnels.len()), (2, 6, 17, 5));
}

#[test]
fn invalid_values_are_errors_without_the_content() {
    for extra in [
        "UPDATE port_rules SET port = 70000;",
        "UPDATE vps SET ssh_port = 'SENTINELA';",
        "UPDATE vps SET wg_private_key = CAST('SENTINELA' AS BLOB);",
        "UPDATE lxc SET vmid = -1;",
    ] {
        let error = try_load(extra).unwrap_err();
        assert!(matches!(error, LegacyError::Sqlite(_)), "{extra}");
        assert!(!format!("{error} {error:?}").contains("SENTINELA"), "{error:?}");
    }
}

#[test]
fn unknown_schema_is_refused() {
    for extra in [
        "ALTER TABLE vps DROP COLUMN ssh_host_key;",
        "ALTER TABLE lxc DROP COLUMN wg_public_key;",
        "ALTER TABLE port_rules DROP COLUMN source;",
        "ALTER TABLE cf_tunnels DROP COLUMN tunnel_id;",
        "ALTER TABLE api_credentials DROP COLUMN account_id;",
        "DROP TABLE sites;",
    ] {
        assert!(matches!(try_load(extra), Err(LegacyError::UnsupportedSchema)), "{extra}");
    }
}

#[test]
fn missing_database_is_not_created() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(read_secrets(&dir.path().join("data.db")), Err(LegacyError::NotFound)));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

const KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nSENTINELA\n-----END OPENSSH PRIVATE KEY-----\n";

/// Pasta do WG Manager com uma chave, ao lado de um arquivo que não é dela.
fn key_folder() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("wgm");
    std::fs::create_dir_all(base.join("keys")).unwrap();
    std::fs::write(base.join("keys/vps.key"), KEY).unwrap();
    std::fs::write(dir.path().join("fora.key"), KEY).unwrap();
    (dir, base)
}

#[test]
fn reads_a_key_inside_the_folder() {
    let (_dir, base) = key_folder();
    let key = read_ssh_key(&base, &base.join("keys/vps.key")).unwrap();
    assert_eq!(key.expose(), KEY);
    assert_eq!(format!("{key:?}"), "***");
    assert_eq!(read_ssh_key(&base, Path::new("keys/vps.key")).unwrap().expose(), KEY, "caminho relativo à pasta");
}

#[test]
fn key_outside_the_folder_is_refused() {
    let (dir, base) = key_folder();
    for path in [dir.path().join("fora.key"), base.join("../fora.key"), base.join("keys/../../fora.key")] {
        assert!(matches!(read_ssh_key(&base, &path), Err(KeyError::Outside)), "{path:?}");
    }
}

#[test]
fn symlinks_are_not_followed() {
    let (dir, base) = key_folder();
    symlink(dir.path().join("fora.key"), base.join("fora")).unwrap();
    symlink(base.join("keys/vps.key"), base.join("dentro")).unwrap();
    symlink(base.join("keys"), base.join("pasta")).unwrap();
    for path in ["fora", "dentro", "pasta/vps.key"] {
        assert!(matches!(read_ssh_key(&base, &base.join(path)), Err(KeyError::Outside)), "{path}");
    }
}

#[test]
fn only_a_regular_key_file_is_read() {
    let (_dir, base) = key_folder();
    let write = |name: &str, content: &[u8]| std::fs::write(base.join(name), content).unwrap();
    let read = |name: &str| read_ssh_key(&base, &base.join(name));
    assert!(matches!(read("keys"), Err(KeyError::NotAFile)));
    let _socket = std::os::unix::net::UnixListener::bind(base.join("s")).unwrap();
    assert!(matches!(read("s"), Err(KeyError::NotAFile)));
    let padded = |size: usize| format!("{KEY}{}", "\n".repeat(size - KEY.len()));
    write("limite", padded(16 * 1024).as_bytes());
    assert!(read("limite").is_ok());
    write("grande", padded(16 * 1024 + 1).as_bytes());
    assert!(matches!(read("grande"), Err(KeyError::TooLarge)));
    write("vazio", b"");
    write("texto", b"outra coisa");
    write("binario", b"PRIVATE KEY \xff");
    for name in ["vazio", "texto", "binario"] {
        assert!(matches!(read(name), Err(KeyError::Invalid)), "{name}");
    }
    assert!(matches!(read("ausente"), Err(KeyError::Io(_))));
}
