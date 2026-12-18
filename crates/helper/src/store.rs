//! Banco de rede do helper: cadastro, segredos cifrados, auditoria e andamento da troca.
//!
//! Cada registro tem duas partes. `config` é o que o usuário decidiu e só muda em [`Store::change`], que confere a
//! revisão. `seen` é o que foi observado por último e não altera a revisão.

use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io;
use std::net::Ipv4Addr;
use std::ops::Deref;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use network::{Hostname, Iface, Name, Path as NetPath, PortNumber, Protocol, User, WgKey};
use protocol::network::{
    Grant, PeerRole, PeerView, Reach, RouteView, Seen, Stage, TakeoverView, Target, TunnelPlace, TunnelState,
    TunnelView, VpsState,
};
use pve_client::Secret;
use rusqlite::types::{FromSqlError, Type, Value, ValueRef};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params_from_iter};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::vault::{Vault, VaultError};

/// Nome do arquivo do banco dentro da pasta do helper.
pub(crate) const FILE: &str = "network.db";

/// Cada item leva o banco da versão `n` para a `n + 1`. Nunca altere um item já publicado.
///
/// `AUTOINCREMENT` impede que um id removido volte a ser usado: ele identifica as regras no `iptables`.
const MIGRATIONS: [&str; 1] = ["
    CREATE TABLE meta (id INTEGER PRIMARY KEY CHECK (id = 1), revision INTEGER NOT NULL, key_check BLOB) STRICT;
    INSERT INTO meta (id, revision) VALUES (1, 0);
    CREATE TABLE vps (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        host TEXT NOT NULL,
        port INTEGER NOT NULL,
        user TEXT NOT NULL,
        host_key TEXT,
        address TEXT,
        gateway TEXT,
        public TEXT,
        wg TEXT,
        wg_key TEXT,
        wg_port INTEGER,
        host_wg TEXT,
        host_lan TEXT,
        seen TEXT,
        ssh_key BLOB,
        wg_private BLOB,
        host_private BLOB
    ) STRICT;
    CREATE TABLE peers (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        vps INTEGER NOT NULL REFERENCES vps (id) ON DELETE CASCADE,
        key TEXT NOT NULL,
        name TEXT,
        address TEXT NOT NULL,
        role TEXT NOT NULL,
        seen TEXT,
        private BLOB,
        UNIQUE (vps, key)
    ) STRICT;
    CREATE TABLE forwards (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        vps INTEGER NOT NULL REFERENCES vps (id) ON DELETE CASCADE,
        port INTEGER NOT NULL,
        protocol TEXT NOT NULL,
        target TEXT NOT NULL,
        target_port INTEGER NOT NULL,
        path TEXT NOT NULL,
        path_fixed INTEGER NOT NULL,
        description TEXT,
        enabled INTEGER NOT NULL,
        address TEXT NOT NULL,
        seen TEXT
    ) STRICT;
    CREATE TABLE cf_accounts (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        account TEXT NOT NULL,
        seen TEXT,
        token BLOB
    ) STRICT;
    CREATE TABLE cf_tunnels (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        account INTEGER NOT NULL REFERENCES cf_accounts (id),
        tunnel TEXT NOT NULL,
        name TEXT NOT NULL,
        place TEXT NOT NULL,
        seen TEXT,
        token BLOB
    ) STRICT;
    CREATE TABLE cf_routes (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        tunnel INTEGER NOT NULL REFERENCES cf_tunnels (id) ON DELETE CASCADE,
        host TEXT NOT NULL,
        service TEXT NOT NULL,
        seen TEXT
    ) STRICT;
    CREATE TABLE takeover (id INTEGER PRIMARY KEY CHECK (id = 1), progress TEXT NOT NULL) STRICT;
    CREATE TABLE audit (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        at INTEGER NOT NULL DEFAULT (unixepoch()),
        user TEXT NOT NULL,
        action TEXT NOT NULL,
        target TEXT NOT NULL,
        result TEXT NOT NULL
    ) STRICT;
"];

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("os dados mudaram desde a leitura")]
    Stale,
    #[error("registro não encontrado")]
    NotFound,
    /// Id ou chave repetidos, dono inexistente ou registro ainda em uso por outro.
    #[error("conflito com outro registro")]
    Conflict,
    #[error("o banco foi criado por uma versão mais nova do ProxHaven")]
    Newer,
    #[error("o banco usa outra chave mestra; restaure a cópia da chave")]
    WrongKey,
    #[error(transparent)]
    Vault(#[from] VaultError),
    #[error("falha no banco: {0}")]
    Sqlite(rusqlite::Error),
    #[error("sem acesso ao banco: {0}")]
    Io(#[from] io::Error),
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::ConstraintViolation) => Self::Conflict,
            _ => Self::Sqlite(error),
        }
    }
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

// ── Registros ────────────────────────────────────────────────────────────────────────────────

/// Registro com id próprio. Só os tipos deste módulo o implementam.
pub trait Entity: Sized + sealed::Columns {
    /// O que foi observado por último.
    type Seen: Serialize + DeserializeOwned + Default;
}

mod sealed {
    use rusqlite::types::Value;

    pub trait Columns: Sized {
        const TABLE: &'static str;
        const NAMES: &'static [&'static str];
        fn values(&self) -> Vec<Value>;
        fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self>;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stored<E: Entity> {
    pub id: i64,
    pub config: E,
    pub seen: E::Seen,
}

/// Cada campo é uma coluna de mesmo nome.
macro_rules! entity {
    ($(#[$doc:meta])* $name:ident, $table:literal, $seen:ty, {
        $($(#[$field_doc:meta])* $field:ident: $type:ty,)*
    }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $name {
            $($(#[$field_doc])* pub $field: $type,)*
        }

        impl sealed::Columns for $name {
            const TABLE: &'static str = $table;
            const NAMES: &'static [&'static str] = &[$(stringify!($field)),*];

            fn values(&self) -> Vec<Value> {
                vec![$(to_column(&self.$field)),*]
            }

            fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
                Ok(Self { $($field: from_column(row, stringify!($field))?),* })
            }
        }

        impl Entity for $name {
            type Seen = $seen;
        }
    };
}

entity!(Vps, "vps", VpsSeen, {
    name: Name,
    host: Hostname,
    port: PortNumber,
    user: User,
    /// Identidade SSH confirmada, como `tipo base64`.
    host_key: Option<String>,
    /// Endereço da VPS no túnel, com máscara.
    address: Option<String>,
    /// Endereço do servidor Proxmox no túnel.
    gateway: Option<Ipv4Addr>,
    /// Interface pública da VPS.
    public: Option<Iface>,
    /// Interface do WireGuard na VPS.
    wg: Option<Iface>,
    wg_key: Option<WgKey>,
    wg_port: Option<PortNumber>,
    /// Interface deste túnel no servidor Proxmox.
    host_wg: Option<Iface>,
    /// Interface da rede local no servidor Proxmox.
    host_lan: Option<Iface>,
});

entity!(
    /// Participante do WireGuard de uma VPS.
    Peer, "peers", PeerSeen, {
        vps: i64,
        key: WgKey,
        name: Option<Name>,
        address: String,
        role: PeerRole,
    }
);

entity!(Forward, "forwards", ForwardSeen, {
    vps: i64,
    port: PortNumber,
    protocol: Protocol,
    target: Target,
    target_port: PortNumber,
    path: NetPath,
    /// Escolhido pelo usuário, e não automático.
    path_fixed: bool,
    description: Option<Name>,
    enabled: bool,
    /// Endereço usado agora pela regra.
    address: Ipv4Addr,
});

entity!(
    /// Conta do Cloudflare.
    Account, "cf_accounts", AccountSeen, {
        name: Name,
        account: String,
    }
);

entity!(
    /// Túnel do Cloudflare adotado pelo painel.
    Tunnel, "cf_tunnels", TunnelSeen, {
        account: i64,
        /// Identificador no Cloudflare.
        tunnel: String,
        name: String,
        place: TunnelPlace,
    }
);

entity!(
    /// Endereço público criado pelo painel. Os demais só aparecem em [`TunnelSeen`].
    Route, "cf_routes", (), {
        tunnel: i64,
        host: String,
        service: String,
    }
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VpsSeen {
    pub state: VpsState,
    /// Identidade SSH apresentada e ainda não confirmada.
    pub host_key: Option<String>,
    pub checked_at: Option<i64>,
    /// Participantes vistos na VPS que o painel não cadastrou.
    #[serde(default)]
    pub others: Vec<PeerView>,
}

impl Default for VpsSeen {
    fn default() -> Self {
        Self { state: VpsState::Untrusted, host_key: None, checked_at: None, others: Vec::new() }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerSeen {
    pub last_seen: Option<i64>,
    pub rx: u64,
    pub tx: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardSeen {
    pub on_vps: Seen,
    pub on_host: Option<Seen>,
    pub reach: Reach,
}

impl Default for ForwardSeen {
    fn default() -> Self {
        Self { on_vps: Seen::NoAnswer, on_host: None, reach: Reach::Untested }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountSeen {
    /// Permissões que faltam ao token. `None` se ainda não foi conferido.
    pub missing: Option<Vec<Grant>>,
    /// Túneis da conta que o painel não adotou.
    pub others: Vec<TunnelView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TunnelSeen {
    pub state: TunnelState,
    /// Todos os endereços do túnel, como lidos do Cloudflare.
    pub routes: Vec<RouteView>,
}

impl Default for TunnelSeen {
    fn default() -> Self {
        Self { state: TunnelState::Unknown, routes: Vec::new() }
    }
}

/// Andamento da troca do WG Manager.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Takeover {
    pub view: TakeoverView,
    /// Pasta das cópias de segurança já conferidas.
    pub backup: Option<PathBuf>,
    /// Última entrada da auditoria antes da troca. As seguintes deixam de valer ao voltar.
    #[serde(default)]
    pub audit_from: i64,
}

impl Default for Takeover {
    fn default() -> Self {
        let view =
            TakeoverView { stage: Stage::Idle, findings: Vec::new(), places: Vec::new(), changes_since: Vec::new() };
        Self { view, backup: None, audit_from: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub id: i64,
    /// Segundos desde 1970 (UTC).
    pub at: i64,
    pub user: String,
    pub action: String,
    pub target: String,
    pub result: String,
}

/// Cada segredo guardado, com o id do registro a que pertence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretOf {
    /// Chave privada do SSH de uma VPS.
    SshKey(i64),
    /// Chave privada do WireGuard da VPS.
    VpsWireguard(i64),
    /// Chave privada do servidor Proxmox no túnel com esta VPS.
    HostWireguard(i64),
    /// Chave privada de um participante.
    PeerWireguard(i64),
    /// Token da API de uma conta do Cloudflare.
    AccountToken(i64),
    /// Token do `cloudflared` de um túnel.
    TunnelToken(i64),
}

impl SecretOf {
    fn place(self) -> (&'static str, &'static str, i64) {
        match self {
            Self::SshKey(id) => ("vps", "ssh_key", id),
            Self::VpsWireguard(id) => ("vps", "wg_private", id),
            Self::HostWireguard(id) => ("vps", "host_private", id),
            Self::PeerWireguard(id) => ("peers", "private", id),
            Self::AccountToken(id) => ("cf_accounts", "token", id),
            Self::TunnelToken(id) => ("cf_tunnels", "token", id),
        }
    }

    fn owner(self) -> String {
        let (table, column, id) = self.place();
        format!("{table}:{id}:{column}")
    }
}

// ── Colunas ──────────────────────────────────────────────────────────────────────────────────

/// Textos e números viram colunas simples; valores compostos viram JSON.
fn to_column<T: Serialize>(value: &T) -> Value {
    match serde_json::to_value(value) {
        Ok(Json::Null) | Err(_) => Value::Null,
        Ok(Json::Bool(flag)) => Value::Integer(flag.into()),
        Ok(Json::Number(number)) => number.as_i64().map_or(Value::Null, Value::Integer),
        Ok(Json::String(text)) => Value::Text(text),
        Ok(json) => Value::Text(json.to_string()),
    }
}

/// Passa pela mesma validação dos pedidos: um valor inválido no banco é erro, e não vira comando.
fn from_column<T: DeserializeOwned>(row: &Row<'_>, name: &str) -> rusqlite::Result<T> {
    let value = row.get_ref(name)?;
    let parsed = match value {
        ValueRef::Null => serde_json::from_value(Json::Null),
        ValueRef::Integer(number) => {
            serde_json::from_value(number.into()).or_else(|_| serde_json::from_value((number != 0).into()))
        }
        _ => {
            let text = value.as_str()?;
            serde_json::from_value(text.into()).or_else(|_| serde_json::from_str(text))
        }
    };
    parsed.map_err(|e| {
        let error = FromSqlError::Other(format!("{name}: {e}").into());
        rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
    })
}

fn stored<E: Entity>(row: &Row<'_>) -> rusqlite::Result<Stored<E>> {
    // Uma observação ilegível se refaz na próxima leitura.
    let seen = from_column(row, "seen").unwrap_or_default();
    Ok(Stored { id: row.get("id")?, config: E::read(row)?, seen })
}

fn one_row(changed: usize) -> Result<()> {
    if changed == 1 { Ok(()) } else { Err(StoreError::NotFound) }
}

// ── Acesso ───────────────────────────────────────────────────────────────────────────────────

/// Leitura do banco.
pub struct View<'a> {
    db: &'a Connection,
    vault: &'a Vault,
}

impl View<'_> {
    /// Todos os registros, por ordem de id.
    pub fn list<E: Entity>(&self) -> Result<Vec<Stored<E>>> {
        let mut query = self.db.prepare(&format!("SELECT * FROM {} ORDER BY id", E::TABLE))?;
        let rows = query.query_map([], stored)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get<E: Entity>(&self, id: i64) -> Result<Option<Stored<E>>> {
        let sql = format!("SELECT * FROM {} WHERE id = ?1", E::TABLE);
        Ok(self.db.query_row(&sql, [id], stored).optional()?)
    }

    /// `None` se o registro existe, mas não tem este segredo.
    pub fn secret(&self, of: SecretOf) -> Result<Option<Secret>> {
        let (table, column, id) = of.place();
        let sql = format!("SELECT {column} FROM {table} WHERE id = ?1");
        let sealed: Option<Vec<u8>> =
            self.db.query_row(&sql, [id], |r| r.get(0)).optional()?.ok_or(StoreError::NotFound)?;
        Ok(sealed.map(|sealed| self.vault.open_sealed(&of.owner(), &sealed)).transpose()?)
    }

    pub fn revision(&self) -> Result<u64> {
        Ok(revision(self.db)?)
    }

    /// Id que o próximo [`Tx::add`] sem id receberia. Serve para gerar as regras antes de gravar.
    pub fn next_id<E: Entity>(&self) -> Result<i64> {
        let sql = "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name = ?1), 0) + 1";
        Ok(self.db.query_row(sql, [E::TABLE], |r| r.get(0))?)
    }

    pub fn takeover(&self) -> Result<Takeover> {
        let read = |row: &Row<'_>| from_column(row, "progress");
        Ok(self.db.query_row("SELECT progress FROM takeover", [], read).optional()?.unwrap_or_default())
    }
}

/// Leitura e escrita dentro de uma transação.
pub struct Tx<'a>(View<'a>);

impl<'a> Deref for Tx<'a> {
    type Target = View<'a>;

    fn deref(&self) -> &View<'a> {
        &self.0
    }
}

impl Tx<'_> {
    /// Cria um registro e devolve o id. Na importação, `id` mantém o número de origem.
    pub fn add<E: Entity>(&self, id: Option<i64>, config: &E) -> Result<i64> {
        let marks = ", ?".repeat(E::NAMES.len());
        let sql = format!("INSERT INTO {} (id, {}) VALUES (?{marks})", E::TABLE, E::NAMES.join(", "));
        let values = std::iter::once(id.map_or(Value::Null, Value::Integer)).chain(config.values());
        self.db.execute(&sql, params_from_iter(values))?;
        Ok(self.db.last_insert_rowid())
    }

    /// Mantém os segredos e o que foi observado.
    pub fn update<E: Entity>(&self, id: i64, config: &E) -> Result<()> {
        let sql = format!("UPDATE {} SET {} = ? WHERE id = ?", E::TABLE, E::NAMES.join(" = ?, "));
        let values = config.values().into_iter().chain([Value::Integer(id)]);
        one_row(self.db.execute(&sql, params_from_iter(values))?)
    }

    /// Remove também os segredos. Uma VPS leva participantes e portas; um túnel, os endereços. Uma conta com túneis
    /// é recusada com [`StoreError::Conflict`].
    pub fn remove<E: Entity>(&self, id: i64) -> Result<()> {
        one_row(self.db.execute(&format!("DELETE FROM {} WHERE id = ?1", E::TABLE), [id])?)
    }

    pub fn saw<E: Entity>(&self, id: i64, seen: &E::Seen) -> Result<()> {
        let sql = format!("UPDATE {} SET seen = ?2 WHERE id = ?1", E::TABLE);
        one_row(self.db.execute(&sql, (id, to_column(seen)))?)
    }

    pub fn set_secret(&self, of: SecretOf, secret: &Secret) -> Result<()> {
        self.write_secret(of, Some(self.vault.seal(&of.owner(), secret)?))
    }

    pub fn clear_secret(&self, of: SecretOf) -> Result<()> {
        self.write_secret(of, None)
    }

    fn write_secret(&self, of: SecretOf, sealed: Option<Vec<u8>>) -> Result<()> {
        let (table, column, id) = of.place();
        one_row(self.db.execute(&format!("UPDATE {table} SET {column} = ?2 WHERE id = ?1"), (id, sealed))?)
    }

    pub fn save_takeover(&self, takeover: &Takeover) -> Result<()> {
        let sql = "INSERT INTO takeover (id, progress) VALUES (1, ?1)
                   ON CONFLICT (id) DO UPDATE SET progress = excluded.progress";
        self.db.execute(sql, [to_column(takeover)])?;
        Ok(())
    }
}

/// Banco de rede. Os métodos travam a conexão: dentro de `read` e `change`, use só o que a função recebe.
pub struct Store {
    db: Mutex<Connection>,
    vault: Vault,
}

impl Store {
    pub fn open(dir: &Path, vault: Vault) -> Result<Self> {
        if !dir.exists() {
            if let Some(parent) = dir.parent() {
                fs::create_dir_all(parent)?;
            }
            DirBuilder::new().mode(0o700).create(dir)?;
        }
        fs::set_permissions(dir, Permissions::from_mode(0o700))?;
        // O SQLite repete nos arquivos auxiliares a permissão do principal.
        let file = dir.join(FILE);
        OpenOptions::new().append(true).create(true).mode(0o600).open(&file)?;
        fs::set_permissions(&file, Permissions::from_mode(0o600))?;

        let mut db = Connection::open(&file)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        let version: u32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let pending = MIGRATIONS.get(version as usize..).ok_or(StoreError::Newer)?;
        let tx = db.transaction()?;
        for step in pending {
            tx.execute_batch(step)?;
        }
        tx.pragma_update(None, "user_version", MIGRATIONS.len() as u32)?;
        check_key(&tx, &vault)?;
        tx.commit()?;
        Ok(Self { db: Mutex::new(db), vault })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn revision(&self) -> Result<u64> {
        Ok(revision(&self.lock())?)
    }

    pub fn read<T>(&self, f: impl FnOnce(&View<'_>) -> Result<T>) -> Result<T> {
        f(&View { db: &self.lock(), vault: &self.vault })
    }

    /// Altera o cadastro. Recusa com [`StoreError::Stale`] se `expected` não for a revisão atual; se `f` falhar, nada
    /// é gravado. Ao confirmar, a revisão passa a `expected + 1`.
    pub fn change<T>(&self, expected: u64, f: impl FnOnce(&Tx<'_>) -> Result<T>) -> Result<T> {
        self.transaction(|tx| {
            if revision(tx.db)? != expected {
                return Err(StoreError::Stale);
            }
            let result = f(tx)?;
            tx.db.execute("UPDATE meta SET revision = revision + 1", [])?;
            Ok(result)
        })
    }

    /// Registra o que foi observado, sem alterar a revisão.
    pub fn saw<E: Entity>(&self, id: i64, seen: &E::Seen) -> Result<()> {
        self.transaction(|tx| tx.saw::<E>(id, seen))
    }

    /// Registra o andamento da troca, sem alterar a revisão.
    pub fn save_takeover(&self, takeover: &Takeover) -> Result<()> {
        self.transaction(|tx| tx.save_takeover(takeover))
    }

    fn transaction<T>(&self, f: impl FnOnce(&Tx<'_>) -> Result<T>) -> Result<T> {
        let mut db = self.lock();
        let tx = db.transaction()?;
        let result = f(&Tx(View { db: &tx, vault: &self.vault }))?;
        tx.commit()?;
        Ok(result)
    }

    /// Registra uma ação. Nunca inclua segredos em `target` ou `result`.
    pub fn audit(&self, user: &str, action: &str, target: &str, result: &str) -> Result<i64> {
        let db = self.lock();
        let sql = "INSERT INTO audit (user, action, target, result) VALUES (?1, ?2, ?3, ?4)";
        db.execute(sql, [user, action, target, result])?;
        Ok(db.last_insert_rowid())
    }

    pub fn finish_audit(&self, entry: i64, result: &str) {
        let sql = "UPDATE audit SET result = ?2 WHERE id = ?1";
        if let Err(error) = self.lock().execute(sql, (entry, result)) {
            tracing::error!(%error, entry, "não foi possível registrar o resultado da ação");
        }
    }

    /// Ações registradas depois da entrada `after`, por ordem. Com `0`, todas.
    pub fn audit_since(&self, after: i64) -> Result<Vec<AuditEntry>> {
        let db = self.lock();
        let mut query =
            db.prepare("SELECT id, at, user, action, target, result FROM audit WHERE id > ?1 ORDER BY id")?;
        let rows = query.query_map([after], |r| {
            Ok(AuditEntry {
                id: r.get(0)?,
                at: r.get(1)?,
                user: r.get(2)?,
                action: r.get(3)?,
                target: r.get(4)?,
                result: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn revision(db: &Connection) -> rusqlite::Result<u64> {
    db.query_row("SELECT revision FROM meta", [], |r| r.get::<_, i64>(0)).map(i64::cast_unsigned)
}

/// Uma chave trocada é percebida ao abrir, e não só no primeiro segredo lido.
fn check_key(db: &Connection, vault: &Vault) -> Result<()> {
    const OWNER: &str = "meta:1:key_check";
    let sealed: Option<Vec<u8>> = db.query_row("SELECT key_check FROM meta", [], |r| r.get(0))?;
    match sealed {
        Some(sealed) => vault.open_sealed(OWNER, &sealed).map(drop).map_err(|_| StoreError::WrongKey),
        None => {
            let sealed = vault.seal(OWNER, &Secret::new("proxhaven"))?;
            db.execute("UPDATE meta SET key_check = ?1", [sealed])?;
            Ok(())
        }
    }
}
