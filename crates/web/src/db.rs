use std::fs::{DirBuilder, create_dir_all};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension};

/// Cada item leva o banco da versão `n` para a `n + 1`. Nunca altere um item já publicado.
const MIGRATIONS: [&str; 2] = [
    "
    CREATE TABLE prefs (userid TEXT PRIMARY KEY, language TEXT NOT NULL) STRICT;
    CREATE TABLE audit (
        id INTEGER PRIMARY KEY,
        at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
        userid TEXT NOT NULL,
        ip TEXT NOT NULL,
        action TEXT NOT NULL,
        target TEXT NOT NULL,
        result TEXT NOT NULL
    ) STRICT;
",
    "
    CREATE TABLE logins (
        id INTEGER PRIMARY KEY,
        at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
        userid TEXT NOT NULL,
        ip TEXT NOT NULL,
        network TEXT NOT NULL
    ) STRICT;
    CREATE INDEX logins_userid ON logins (userid, at);
",
];

/// Dados do painel: preferências e registro de ações. Nenhum segredo fica aqui.
pub struct Db(Mutex<Connection>);

impl Db {
    pub fn open(dir: &Path) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        if !dir.exists() {
            if let Some(parent) = dir.parent() {
                create_dir_all(parent)?;
            }
            DirBuilder::new().mode(0o700).create(dir)?;
        }
        let mut db = Connection::open(dir.join("proxhaven.db"))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        let version: u32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let version = version as usize;
        if version > MIGRATIONS.len() {
            return Err("o banco foi criado por uma versão mais nova do ProxHaven".into());
        }
        let tx = db.transaction()?;
        for step in &MIGRATIONS[version..] {
            tx.execute_batch(step)?;
        }
        tx.pragma_update(None, "user_version", MIGRATIONS.len() as u32)?;
        tx.commit()?;
        Ok(Self(Mutex::new(db)))
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn language(&self, userid: &str) -> rusqlite::Result<Option<String>> {
        self.lock().query_row("SELECT language FROM prefs WHERE userid = ?1", [userid], |r| r.get(0)).optional()
    }

    pub fn set_language(&self, userid: &str, language: &str) -> rusqlite::Result<()> {
        let sql = "INSERT INTO prefs (userid, language) VALUES (?1, ?2)
                   ON CONFLICT (userid) DO UPDATE SET language = excluded.language";
        self.lock().execute(sql, [userid, language]).map(drop)
    }

    /// Guarda uma entrada no painel e descarta as antigas. `network` junta os endereços de uma mesma casa.
    pub fn record_login(&self, userid: &str, ip: &str, network: &str) -> rusqlite::Result<()> {
        let db = self.lock();
        db.execute("DELETE FROM logins WHERE at < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-90 days')", [])?;
        db.execute("INSERT INTO logins (userid, ip, network) VALUES (?1, ?2, ?3)", [userid, ip, network]).map(drop)
    }

    /// Esta conta já entrou deste lugar nos últimos 30 dias.
    pub fn knows_login(&self, account: &str, network: &str) -> rusqlite::Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM logins WHERE userid = ?1 AND network = ?2
                   AND at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-30 days'))";
        self.lock().query_row(sql, [account, network], |r| r.get(0))
    }

    /// Entradas da conta, da mais nova para a mais antiga: horário e endereço.
    pub fn logins(&self, userid: &str) -> rusqlite::Result<Vec<(String, String)>> {
        let db = self.lock();
        let mut query = db.prepare("SELECT at, ip FROM logins WHERE userid = ?1 ORDER BY id DESC LIMIT 20")?;
        query.query_map([userid], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    }

    /// Registra uma ação antes de executá-la. Sem registro, a ação não acontece.
    pub fn audit(&self, userid: &str, ip: &str, action: &str, target: &str) -> rusqlite::Result<i64> {
        let db = self.lock();
        let sql = "INSERT INTO audit (userid, ip, action, target, result) VALUES (?1, ?2, ?3, ?4, 'running')";
        db.execute(sql, [userid, ip, action, target])?;
        Ok(db.last_insert_rowid())
    }

    pub fn finish_audit(&self, entry: i64, result: &str) {
        let sql = "UPDATE audit SET result = ?2 WHERE id = ?1";
        if let Err(error) = self.lock().execute(sql, (entry, result)) {
            tracing::error!(%error, entry, "não foi possível registrar o resultado da ação");
        }
    }
}
