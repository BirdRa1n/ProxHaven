use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags, Row};

use crate::{
    LegacyCredential, LegacyData, LegacyError, LegacyGuest, LegacyRoute, LegacyRule, LegacySite, LegacyTunnel,
    LegacyVps, Proto,
};

/// Tabelas e colunas usadas na migração. Sem alguma delas, o banco é de outra versão.
const SCHEMA: [(&str, &str); 7] = [
    (
        "vps",
        "id name host ssh_port ssh_user ssh_key_path ssh_host_key wg_public_key wg_private_key wg_address \
         wg_listen_port wg_interface pub_interface gw_ip gw_iface lan_iface",
    ),
    ("lxc", "id vmid name wg_public_key wg_private_key wg_address wg_vps_id"),
    ("port_rules", "id vps_id lxc_id vmid port protocol mode target_ip target_port description enabled source"),
    ("cf_tunnels", "id lxc_id name tunnel_id token account_id api_token cred_id"),
    ("cf_routes", "id tunnel_id public_url service"),
    ("api_credentials", "id name provider account_id api_token"),
    ("sites", "id hostname upstream_ip upstream_port vmid enabled"),
];

/// Faz uma cópia consistente, mesmo com o WG Manager em uso. A origem é aberta só para leitura.
pub fn snapshot(source: &Path, dest: &Path) -> Result<(), LegacyError> {
    let from = open(source)?;
    from.busy_timeout(Duration::from_secs(5))?;
    let mut to = Connection::open(dest)?;
    Backup::new(&from, &mut to)?.run_to_completion(256, Duration::from_millis(20), None)?;
    Ok(())
}

fn open(path: &Path) -> Result<Connection, LegacyError> {
    // Falta de permissão não é o mesmo que o WG Manager não existir.
    match std::fs::metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(LegacyError::NotFound),
        Err(error) => return Err(error.into()),
        Ok(_) => {}
    }
    Ok(Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?)
}

/// Abre só para leitura e confere a versão do banco.
pub(crate) fn open_checked(path: &Path) -> Result<Connection, LegacyError> {
    let db = open(path)?;
    check_schema(&db)?;
    Ok(db)
}

pub fn read(path: &Path) -> Result<LegacyData, LegacyError> {
    let db = open_checked(path)?;
    let present = |column: &str| format!("({column} IS NOT NULL AND {column} <> '')");
    Ok(LegacyData {
        vps: rows(&db, &format!("SELECT id, name, {} FROM vps ORDER BY id", present("wg_private_key")), |r| {
            Ok(LegacyVps { id: r.get(0)?, name: r.get(1)?, has_key: r.get(2)? })
        })?,
        guests: rows(&db, "SELECT id, vmid, name, wg_address FROM lxc ORDER BY id", |r| {
            let address: Option<String> = r.get(3)?;
            Ok(LegacyGuest {
                id: r.get(0)?,
                vmid: r.get(1)?,
                name: r.get(2)?,
                wg_ip: address.and_then(|a| a.split('/').next().map(str::to_owned)).filter(|a| !a.is_empty()),
            })
        })?,
        rules: rows(
            &db,
            "SELECT id, vps_id, lxc_id, vmid, port, protocol, target_ip, target_port, description,
                    COALESCE(enabled, 0) FROM port_rules ORDER BY id",
            |r| {
                let protocol: Option<String> = r.get(5)?;
                Ok(LegacyRule {
                    id: r.get(0)?,
                    vps_id: r.get(1)?,
                    guest_id: r.get(2)?,
                    vmid: r.get(3)?,
                    port: r.get(4)?,
                    protocols: protocols(protocol.as_deref()),
                    target_ip: r.get(6)?,
                    target_port: r.get(7)?,
                    description: r.get(8)?,
                    enabled: r.get(9)?,
                })
            },
        )?,
        tunnels: rows(
            &db,
            &format!(
                "SELECT id, lxc_id, name, {} AND ({} OR cred_id IS NOT NULL) FROM cf_tunnels ORDER BY id",
                present("token"),
                present("api_token")
            ),
            |r| Ok(LegacyTunnel { id: r.get(0)?, guest_id: r.get(1)?, name: r.get(2)?, has_token: r.get(3)? }),
        )?,
        routes: routes(&db)?,
        credentials: rows(
            &db,
            &format!("SELECT id, name, {} FROM api_credentials ORDER BY id", present("api_token")),
            |r| Ok(LegacyCredential { id: r.get(0)?, name: r.get(1)?, has_token: r.get(2)? }),
        )?,
        sites: rows(
            &db,
            "SELECT id, hostname, upstream_ip, upstream_port, vmid, COALESCE(enabled, 1) FROM sites ORDER BY id",
            |r| {
                Ok(LegacySite {
                    id: r.get(0)?,
                    hostname: r.get(1)?,
                    upstream_ip: r.get(2)?,
                    upstream_port: r.get(3)?,
                    vmid: r.get(4)?,
                    enabled: r.get(5)?,
                })
            },
        )?,
        host_rules: Vec::new(),
    })
}

fn check_schema(db: &Connection) -> Result<(), LegacyError> {
    for (table, columns) in SCHEMA {
        let mut statement = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
        let found: Vec<String> = statement.query_map([table], |r| r.get(0))?.collect::<Result<_, _>>()?;
        if !columns.split_whitespace().all(|c| found.iter().any(|f| f == c)) {
            return Err(LegacyError::UnsupportedSchema);
        }
    }
    Ok(())
}

pub(crate) fn protocols(stored: Option<&str>) -> Vec<Proto> {
    match stored {
        Some("udp") => vec![Proto::Udp],
        Some("both") => vec![Proto::Tcp, Proto::Udp],
        _ => vec![Proto::Tcp],
    }
}

pub(crate) fn routes(db: &Connection) -> rusqlite::Result<Vec<LegacyRoute>> {
    rows(db, "SELECT id, tunnel_id, public_url, service FROM cf_routes ORDER BY id", |r| {
        Ok(LegacyRoute { id: r.get(0)?, tunnel_id: r.get(1)?, public_url: r.get(2)?, service: r.get(3)? })
    })
}

pub(crate) fn rows<T>(
    db: &Connection,
    sql: &str,
    map: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    db.prepare(sql)?.query_map([], map)?.collect()
}
