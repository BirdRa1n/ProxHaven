use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use helper::store::{
    Account, AccountSeen, Forward, ForwardSeen, Peer, PeerSeen, Route, SecretOf, Store, StoreError, Takeover, Tunnel,
    TunnelSeen, Vps, VpsSeen,
};
use helper::vault::{Vault, VaultError};
use network::{Path as NetPath, PortNumber, Protocol, WgKey};
use protocol::network::{
    DnsState, Grant, PeerRole, Reach, RouteView, Seen, Stage, Target, TunnelPlace, TunnelState, TunnelView, VpsState,
};
use pve_client::Secret;
use tempfile::TempDir;

const SECRET: &str = "segredo-ficticio-0123456789";

fn mode(path: impl AsRef<Path>) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

struct Fixture {
    dir: TempDir,
    key: PathBuf,
    data: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    Fixture { key: dir.path().join("etc/helper.key"), data: dir.path().join("data"), dir }
}

impl Fixture {
    fn vault(&self) -> Result<Vault, VaultError> {
        Vault::open(&self.key, &self.data)
    }

    fn store(&self) -> Store {
        Store::open(&self.data, self.vault().unwrap()).unwrap()
    }
}

// ── Cofre ────────────────────────────────────────────────────────────────────────────────────

#[test]
fn sealed_secrets_open_only_for_their_owner() {
    let f = fixture();
    let vault = f.vault().unwrap();
    let sealed = vault.seal("vps:1:ssh_key", &Secret::new(SECRET)).unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains(SECRET));
    assert_ne!(sealed, vault.seal("vps:1:ssh_key", &Secret::new(SECRET)).unwrap());
    // A chave lida do arquivo é a mesma da primeira vez.
    let again = f.vault().unwrap();
    assert_eq!(again.open_sealed("vps:1:ssh_key", &sealed).unwrap().expose(), SECRET);

    assert!(matches!(again.open_sealed("vps:2:ssh_key", &sealed), Err(VaultError::Tampered)));
    for index in 0..sealed.len() {
        let mut changed = sealed.clone();
        changed[index] ^= 1;
        assert!(matches!(again.open_sealed("vps:1:ssh_key", &changed), Err(VaultError::Tampered)), "byte {index}");
    }
    assert!(matches!(again.open_sealed("vps:1:ssh_key", &sealed[..5]), Err(VaultError::Tampered)));
}

#[test]
fn the_key_is_private_and_never_shown() {
    let f = fixture();
    let vault = f.vault().unwrap();
    assert_eq!(mode(&f.key), 0o600);
    let key = fs::read_to_string(&f.key).unwrap();
    assert!(!format!("{vault:?}").contains(key.trim()));
    assert_eq!(fs::read_dir(f.key.parent().unwrap()).unwrap().count(), 1);

    fs::set_permissions(&f.key, fs::Permissions::from_mode(0o640)).unwrap();
    assert!(matches!(f.vault(), Err(VaultError::KeyExposed)));
}

#[test]
fn a_lost_key_is_not_replaced_when_there_is_data() {
    let f = fixture();
    fs::create_dir(&f.data).unwrap();
    fs::write(f.data.join("network.db"), "").unwrap();
    assert!(matches!(f.vault(), Err(VaultError::KeyLost)));
    assert!(!f.key.exists());
}

#[test]
fn a_damaged_key_is_refused() {
    let f = fixture();
    f.vault().unwrap();
    for damaged in ["", "curta", "!!!!"] {
        fs::write(&f.key, damaged).unwrap();
        assert!(matches!(f.vault(), Err(VaultError::KeyInvalid)), "{damaged:?}");
        assert_eq!(fs::read_to_string(&f.key).unwrap(), damaged);
    }
    drop(f.dir);
}

// ── Banco ────────────────────────────────────────────────────────────────────────────────────

fn port(number: u16) -> PortNumber {
    PortNumber::new(number).unwrap()
}

fn wg_key(byte: &str) -> WgKey {
    format!("{}=", byte.repeat(43)).try_into().unwrap()
}

fn vps() -> Vps {
    Vps {
        name: "VPS de teste".to_owned().try_into().unwrap(),
        host: "vps.example.com".to_owned().try_into().unwrap(),
        port: port(22),
        user: "root".to_owned().try_into().unwrap(),
        host_key: Some("ssh-ed25519 AAAA".into()),
        address: Some("10.9.0.1/24".into()),
        gateway: Some([10, 9, 0, 2].into()),
        public: Some("ens3".to_owned().try_into().unwrap()),
        wg: Some("wg0".to_owned().try_into().unwrap()),
        wg_key: Some(wg_key("A")),
        wg_port: Some(port(51820)),
        host_wg: Some("wg1".to_owned().try_into().unwrap()),
        host_lan: None,
    }
}

fn peer(vps: i64) -> Peer {
    Peer {
        vps,
        key: wg_key("E"),
        name: Some("celular".to_owned().try_into().unwrap()),
        address: "10.9.0.3/32".into(),
        role: PeerRole::Guest { vmid: 101 },
    }
}

fn forward(vps: i64) -> Forward {
    Forward {
        vps,
        port: port(8010),
        protocol: Protocol::Both,
        target: Target::Guest { vmid: 101 },
        target_port: port(80),
        path: NetPath::Host,
        path_fixed: true,
        description: None,
        enabled: true,
        address: [192, 0, 2, 5].into(),
    }
}

fn account() -> Account {
    Account { name: "principal".to_owned().try_into().unwrap(), account: "conta-ficticia".into() }
}

fn tunnel(account: i64) -> Tunnel {
    Tunnel { account, tunnel: "tunel-ficticio".into(), name: "casa".into(), place: TunnelPlace::Host }
}

#[test]
fn every_entity_survives_reopening() {
    let f = fixture();
    let store = f.store();
    let forward_seen = ForwardSeen { on_vps: Seen::Partial, on_host: Some(Seen::Active), reach: Reach::Closed };
    let vps_seen = VpsSeen {
        state: VpsState::Ready,
        host_key: Some("SHA256:x".into()),
        checked_at: Some(7),
        ..VpsSeen::default()
    };
    let peer_seen = PeerSeen { last_seen: Some(1_700_000_000), rx: u64::MAX, tx: 2 };
    let route_view = RouteView {
        host: "app.example.com".into(),
        service: "http://192.0.2.5:80".into(),
        editable: None,
        outside: true,
        dns: DnsState::Elsewhere { to: "198.51.100.7".into() },
        shadowed: false,
    };
    let tunnel_seen = TunnelSeen { state: TunnelState::Healthy, routes: vec![route_view] };
    let found = TunnelView {
        id: None,
        account: 1,
        tunnel: "outro".into(),
        name: "outro".into(),
        place: TunnelPlace::Unknown,
        state: TunnelState::Down,
        routes: vec![],
    };
    let account_seen = AccountSeen { missing: Some(vec![Grant::Dns]), others: vec![found] };

    let ids = store
        .change(0, |tx| {
            let v = tx.add(None, &vps())?;
            let p = tx.add(None, &peer(v))?;
            let w = tx.add(None, &forward(v))?;
            let a = tx.add(None, &account())?;
            let t = tx.add(None, &tunnel(a))?;
            let r = tx.add(None, &Route { tunnel: t, host: "*.example.com".into(), service: "ssh://x:22".into() })?;
            Ok((v, p, w, a, t, r))
        })
        .unwrap();
    let (v, p, w, a, t, r) = ids;
    // Novo registro começa sem nada visto.
    assert_eq!(store.read(|s| s.get::<Vps>(v)).unwrap().unwrap().seen, VpsSeen::default());
    store.saw::<Vps>(v, &vps_seen).unwrap();
    store.saw::<Peer>(p, &peer_seen).unwrap();
    store.saw::<Forward>(w, &forward_seen).unwrap();
    store.saw::<Account>(a, &account_seen).unwrap();
    store.saw::<Tunnel>(t, &tunnel_seen).unwrap();
    // O que foi visto não é mudança: não invalida o que o usuário está editando.
    assert_eq!(store.revision().unwrap(), 1);
    drop(store);

    f.store()
        .read(|s| {
            let found = s.get::<Vps>(v)?.unwrap();
            assert_eq!((found.id, found.config, found.seen), (v, vps(), vps_seen));
            let found = s.get::<Peer>(p)?.unwrap();
            assert_eq!((found.config, found.seen), (peer(v), peer_seen));
            let found = s.get::<Forward>(w)?.unwrap();
            assert_eq!((found.config, found.seen), (forward(v), forward_seen));
            let found = s.get::<Account>(a)?.unwrap();
            assert_eq!((found.config, found.seen), (account(), account_seen));
            let found = s.get::<Tunnel>(t)?.unwrap();
            assert_eq!((found.config, found.seen), (tunnel(a), tunnel_seen));
            assert_eq!(s.get::<Route>(r)?.unwrap().config.host, "*.example.com");
            assert_eq!(s.list::<Route>()?.len(), 1);
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_change_based_on_old_data_is_refused() {
    let f = fixture();
    let store = f.store();
    assert_eq!(store.revision().unwrap(), 0);
    let id = store.change(0, |tx| tx.add(None, &vps())).unwrap();
    let stale = store.change(0, |tx| tx.remove::<Vps>(id));
    assert!(matches!(stale, Err(StoreError::Stale)));
    let failed = store.change(1, |tx| {
        tx.remove::<Vps>(id)?;
        tx.remove::<Vps>(id)
    });
    assert!(matches!(failed, Err(StoreError::NotFound)));
    assert_eq!(store.revision().unwrap(), 1);
    assert_eq!(store.read(|s| s.list::<Vps>()).unwrap().len(), 1);
}

#[test]
fn imported_ids_are_kept_and_never_reused() {
    let f = fixture();
    let store = f.store();
    store
        .change(0, |tx| {
            assert_eq!(tx.add(Some(7), &vps())?, 7);
            assert_eq!(tx.add(Some(15), &forward(7))?, 15);
            assert!(matches!(tx.add(Some(15), &forward(7)), Err(StoreError::Conflict)));
            tx.remove::<Forward>(15)?;
            assert_eq!(tx.add(None, &forward(7))?, 16);
            Ok(())
        })
        .unwrap();
}

#[test]
fn updating_keeps_the_rest_of_the_record() {
    let f = fixture();
    let store = f.store();
    let seen = VpsSeen { state: VpsState::Ready, ..VpsSeen::default() };
    let changed = Vps { gateway: None, port: port(2222), ..vps() };
    let id = store
        .change(0, |tx| {
            let id = tx.add(None, &vps())?;
            tx.saw::<Vps>(id, &seen)?;
            tx.set_secret(SecretOf::SshKey(id), &Secret::new(SECRET))?;
            tx.update(id, &changed)?;
            assert!(matches!(tx.update(99, &vps()), Err(StoreError::NotFound)));
            Ok(id)
        })
        .unwrap();
    let found = store.read(|s| s.get::<Vps>(id)).unwrap().unwrap();
    assert_eq!((found.config, found.seen), (changed, seen));
    assert_eq!(store.read(|s| s.secret(SecretOf::SshKey(id))).unwrap().unwrap().expose(), SECRET);
    assert!(matches!(store.saw::<Vps>(99, &VpsSeen::default()), Err(StoreError::NotFound)));
}

#[test]
fn removing_a_vps_takes_its_peers_and_forwards_but_an_account_in_use_stays() {
    let f = fixture();
    let store = f.store();
    store
        .change(0, |tx| {
            let v = tx.add(None, &vps())?;
            tx.add(None, &peer(v))?;
            tx.add(None, &forward(v))?;
            tx.remove::<Vps>(v)?;
            assert!(tx.list::<Peer>()?.is_empty() && tx.list::<Forward>()?.is_empty());
            assert!(matches!(tx.add(None, &forward(v)), Err(StoreError::Conflict)));

            let a = tx.add(None, &account())?;
            tx.add(None, &tunnel(a))?;
            assert!(matches!(tx.remove::<Account>(a), Err(StoreError::Conflict)));
            Ok(())
        })
        .unwrap();
}

#[test]
fn secrets_are_encrypted_private_and_tied_to_their_record() {
    let f = fixture();
    let store = f.store();
    let all = store
        .change(0, |tx| {
            let v = tx.add(None, &vps())?;
            let other = tx.add(None, &vps())?;
            let p = tx.add(None, &peer(v))?;
            let a = tx.add(None, &account())?;
            let t = tx.add(None, &tunnel(a))?;
            let all = [
                SecretOf::SshKey(v),
                SecretOf::VpsWireguard(v),
                SecretOf::HostWireguard(v),
                SecretOf::PeerWireguard(p),
                SecretOf::AccountToken(a),
                SecretOf::TunnelToken(t),
            ];
            for (n, owner) in all.into_iter().enumerate() {
                assert!(tx.secret(owner)?.is_none());
                tx.set_secret(owner, &Secret::new(format!("{SECRET}-{n}")))?;
            }
            assert!(tx.secret(SecretOf::SshKey(other))?.is_none());
            assert!(matches!(tx.secret(SecretOf::SshKey(99)), Err(StoreError::NotFound)));
            assert!(matches!(tx.set_secret(SecretOf::SshKey(99), &Secret::new("x")), Err(StoreError::NotFound)));
            Ok(all)
        })
        .unwrap();
    for (n, owner) in all.into_iter().enumerate() {
        assert_eq!(store.read(|s| s.secret(owner)).unwrap().unwrap().expose(), format!("{SECRET}-{n}"));
    }
    assert_eq!(mode(&f.data), 0o700);
    for file in fs::read_dir(&f.data).unwrap() {
        let path = file.unwrap().path();
        assert_eq!(mode(&path), 0o600, "{}", path.display());
        assert!(!String::from_utf8_lossy(&fs::read(&path).unwrap()).contains(SECRET), "{}", path.display());
    }

    // Copiado para outra linha, o segredo não abre.
    let raw = rusqlite::Connection::open(f.data.join("network.db")).unwrap();
    raw.execute("UPDATE vps SET ssh_key = (SELECT ssh_key FROM vps WHERE id = 1) WHERE id = 2", []).unwrap();
    let copied = store.read(|s| s.secret(SecretOf::SshKey(2)));
    assert!(matches!(copied, Err(StoreError::Vault(VaultError::Tampered))));

    store.change(1, |tx| tx.clear_secret(all[0])).unwrap();
    assert!(store.read(|s| s.secret(all[0])).unwrap().is_none());
}

#[test]
fn opening_refuses_another_key_and_a_newer_database() {
    let f = fixture();
    drop(f.store());
    let spare = fixture();
    let other = Vault::open(&spare.key, &spare.data).unwrap();
    assert!(matches!(Store::open(&f.data, other), Err(StoreError::WrongKey)));

    let raw = rusqlite::Connection::open(f.data.join("network.db")).unwrap();
    raw.pragma_update(None, "user_version", 999).unwrap();
    assert!(matches!(Store::open(&f.data, f.vault().unwrap()), Err(StoreError::Newer)));
}

#[test]
fn opening_closes_permissions_left_open() {
    let f = fixture();
    fs::create_dir(&f.data).unwrap();
    fs::set_permissions(&f.data, fs::Permissions::from_mode(0o755)).unwrap();
    let _store = f.store();
    assert_eq!(mode(&f.data), 0o700);
}

#[test]
fn takeover_progress_survives_a_restart() {
    let f = fixture();
    let store = f.store();
    assert_eq!(store.read(|s| s.takeover()).unwrap(), Takeover::default());
    let mut takeover = Takeover { backup: Some("/var/backups/ficticio".into()), ..Takeover::default() };
    takeover.view.stage = Stage::Done { undo_until: 9 };
    takeover.view.changes_since = vec!["porta 8010".into()];
    store.save_takeover(&takeover).unwrap();
    assert_eq!(store.revision().unwrap(), 0);
    drop(store);
    assert_eq!(f.store().read(|s| s.takeover()).unwrap(), takeover);
}

#[test]
fn audit_keeps_who_what_and_the_result() {
    let f = fixture();
    let store = f.store();
    let first = store.audit("root@pam", "save_forward", "tcp/8010", "running").unwrap();
    store.finish_audit(first, "ok");
    store.audit("sistema", "move_forward", "15", "failed").unwrap();
    let all = store.audit_since(0).unwrap();
    let text: Vec<_> = all.iter().map(|e| [&*e.user, &e.action, &e.target, &e.result]).collect();
    assert_eq!(text, [["root@pam", "save_forward", "tcp/8010", "ok"], ["sistema", "move_forward", "15", "failed"]]);
    assert!(all[0].at > 1_700_000_000);
    assert_eq!(store.audit_since(first).unwrap().len(), 1);
}

/// Um formato antigo do que foi visto se refaz na próxima leitura; não pode travar a área de rede.
#[test]
fn unreadable_observations_are_forgotten() {
    let f = fixture();
    let store = f.store();
    store.change(0, |tx| tx.add(None, &vps())).unwrap();
    let raw = rusqlite::Connection::open(f.data.join("network.db")).unwrap();
    raw.execute("UPDATE vps SET seen = '{\"state\":\"antigo\"}'", []).unwrap();
    assert_eq!(store.read(|s| s.list::<Vps>()).unwrap()[0].seen, VpsSeen::default());
}
