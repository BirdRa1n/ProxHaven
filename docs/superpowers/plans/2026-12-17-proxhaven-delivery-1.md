# ProxHaven, delivery 1: implementation plan

> [!NOTE]
> **Historical plan.** Delivery 1 is complete; checkboxes were not updated as tasks finished. Some details changed during implementation, most visibly the interface colors (see the [Brasa interface](../specs/2026-12-17-proxhaven-delivery-1-design.md#6-interface)). The code and the guides in [`docs/`](../../README.md) describe the current state.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust panel, installable next to the official one, to see and operate the existing Proxmox machines in three languages and preview the WG Manager migration.

**Architecture:** `proxhaven-web` (no privileges) serves the interface and talks to the Proxmox API with each user's ticket. `proxhaven-helper` (root) answers three read-only operations over a Unix socket. Proxmox is the single source of truth.

**Tech Stack:** Rust 1.100, Tokio, Axum, reqwest + rustls, rusqlite (embedded SQLite), React 18, TypeScript, Vite, react-i18next, xterm.js, noVNC, Vitest, Playwright, cargo-deb.

**Spec:** [2026-12-17-proxhaven-delivery-1-design.md](../specs/2026-12-17-proxhaven-delivery-1-design.md)

**Visual prototype:** https://claude.ai/artifact/XmGC5oeXbMnyaggiXZUFjS ("Chosen version" page)

## Global Constraints

- Branch `proxhaven`, created from `origin/feature/v2-redesign`. Nothing goes to `main` without an explicit request.
- Target: Debian 13 / Proxmox VE 9, amd64. The server needs no Rust, Node or Python.
- `unsafe_code = "forbid"` across the workspace. Clippy without warnings.
- Default port 8787. Configuration in `/etc/proxhaven`, data in `/var/lib/proxhaven`, socket at `/run/proxhaven/helper.sock`.
- No option to skip verification of the Proxmox certificate.
- Passwords, tickets, tokens and keys never appear in a log, error or response, except the VM console's temporary password. Types that hold them implement `Debug` as `***`.
- Session: 8 hours at most, 1 hour without activity. Sign-in: 8 failures in 10 minutes, per address and per account.
- Languages `pt-BR`, `en` and `es` with the same keys. Default: the browser's language; if it is not one of them, `en`.
- API errors: `{"code": "<code>", "detail": "<optional technical text>"}`. The interface translates the code.
- Metric colors: processor `#8B75F0`, memory `#0FA392`, disk `#C9822B`, network `#3E86E8`. Accent `#B9A8FF`. Background `#050509`, card `#0C0C14`.
- No automated test touches the real server. Test data uses fictional names and addresses (`192.0.2.0/24`).

## Review Focus

1. **Proxmox ticket expires with the tab open** (2-hour lifetime): it must be renewed without the user noticing; if renewal fails, return to sign-in and then to the same screen. Tasks 7 and 11.
2. **VM without disk data** (the API reports 0 usage for VMs): show "–", never "0%", and raise no alert. A storage with total 0 must not divide by zero. Task 8.
3. **Machine removed in the official panel while open here**: say it no longer exists and offer a way back to the list. Tasks 8 and 12.
4. **Proxmox restarts mid-use**: keep the last data with its time, retry and recover on its own. Tasks 9 and 12.
5. **Double click on "Shut down"**: create a single task; the second attempt gets `task.busy`. Task 8.

## File structure

```
Cargo.toml  rust-toolchain.toml  deny.toml  .github/workflows/ci.yml
crates/
  pve-client/src/  lib.rs  tls.rs  auth.rs  guests.rs  metrics.rs  tasks.rs  console.rs  error.rs
  pve-mock/src/    lib.rs  main.rs           simulated server, for tests only
  protocol/src/    lib.rs                    messages and socket encoding
  legacy/src/      lib.rs  reader.rs  nat.rs  report.rs
  helper/src/      main.rs  server.rs  ops.rs
  web/src/         main.rs  config.rs  state.rs  session.rs  error.rs  security.rs  db.rs  live.rs  assets.rs
  web/src/routes/  auth.rs  overview.rs  guests.rs  tasks.rs  console.rs  migration.rs  prefs.rs
frontend/src/
  api/  i18n/{pt-BR,en,es}.json  ui/  charts/  pages/{Login,Home,Guest,Console,Migration}.tsx  Layout.tsx
packaging/  proxhaven-web.service  proxhaven-helper.service  proxhaven.sysusers  postinst  prerm  setup.sh
e2e/
```

---

### Task 1: Workspace base

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `deny.toml`, `.github/workflows/ci.yml`, `crates/*/Cargo.toml` with empty `lib.rs`/`main.rs`
- Delete: `backend/`, `frontend/`, `install.sh`, `requirements.txt`, `.env.example`, `version.json` (they remain on `feature/v2-redesign`)
- Modify: `.gitignore` (add `target/`), `README.md`

**Interfaces:**
- Produces: a workspace with inherited lints, used by every crate.

- [ ] **Step 1:** Create the branch: `git switch -c proxhaven origin/feature/v2-redesign`. Bring `docs/superpowers/` along.
- [ ] **Step 2:** Remove the old code and create the workspace with `[workspace.lints.rust] unsafe_code = "forbid"` and `[workspace.lints.clippy] all = "deny"`. `Cargo.lock` is committed.
- [ ] **Step 3:** Create CI with three jobs, in a `debian:trixie` container: `cargo fmt --check`, `cargo clippy --all-targets`, `cargo test`; `cargo audit` and `cargo deny check`; frontend tests (enabled in task 11).
- [ ] **Step 4:** Rewrite `README.md`: what ProxHaven is, "in development" status, a link to the design, WG Manager instructions pointing to the old branch and the sentence "Independent project, not affiliated with Proxmox Server Solutions GmbH."
- [ ] **Step 5:** Run: `cargo clippy --all-targets && cargo test`. Expected: builds without warnings.
- [ ] **Step 6:** Commit: `chore: start the ProxHaven workspace`

---

### Task 2: Proxmox client, connection and sign-in

**Files:**
- Create: `crates/pve-client/src/{lib,tls,auth,error}.rs`, `crates/pve-mock/src/{lib,main}.rs`
- Test: `crates/pve-client/tests/auth.rs`

**Interfaces:**
- Produces:
```rust
pub struct PveClient; // Clone
impl PveClient {
    pub fn new(base: Url, pinned_leaf_der: Vec<u8>) -> Result<Self, PveError>;
    pub async fn login(&self, user: &str, realm: &str, password: &Secret) -> Result<Login, PveError>;
    pub async fn login_totp(&self, pending: &PendingTfa, code: &str) -> Result<Ticket, PveError>;
    pub async fn renew(&self, t: &Ticket) -> Result<Ticket, PveError>;
    pub async fn permissions(&self, t: &Ticket) -> Result<Permissions, PveError>;
    pub async fn realms(&self) -> Result<Vec<Realm>, PveError>;
}
pub enum Login { Done(Ticket), NeedsTfa(PendingTfa) }
pub struct Ticket { pub userid: String, /* private ticket and csrf */ pub issued_at: Instant }
impl Permissions { pub fn has(&self, path: &str, privilege: &str) -> bool } // honors propagation from the parent path
pub enum PveError { Unauthorized, Forbidden, NotFound, Unreachable, CertificateMismatch, Api { status: u16, message: String } }
```
- `pve_mock::MockPve::start() -> MockPve` with `url()`, `leaf_der()`, `calls()` and methods to change state. Accounts: `admin@pve`, `viewer@pve` (only `VM.Audit` on `/vms/201`) and `totp@pve` (code `123456`).

- [ ] **Step 1:** Write the tests, all against `MockPve`:
  - `login_returns_ticket`: `admin@pve` yields `Login::Done` with `userid == "admin@pve"`.
  - `wrong_password_is_unauthorized`.
  - `totp_flow`: `NeedsTfa`, then `login_totp(.., "123456")` works and `"000000"` gives `Unauthorized`.
  - `rejects_other_certificate`: a client created with another certificate gets `CertificateMismatch` and `calls()` is empty.
  - `debug_hides_secrets`: `format!("{ticket:?}")` contains `***` and not the ticket.
  - `viewer_permissions`: `has("/vms/201","VM.Audit")` true and `has("/","Sys.Modify")` false.
- [ ] **Step 2:** Run: `cargo test -p pve-client`. Expected: FAIL, items not defined.
- [ ] **Step 3:** Implement. TLS uses a rustls verifier that requires the presented certificate to be **identical** to the pinned one and delegates signature checks to the crypto provider. This works for both the default certificate and a custom one. 10 s timeout. The second factor uses `tfa-challenge` on `POST /access/ticket`, with password `totp:<code>`.
- [ ] **Step 4:** Run: `cargo test -p pve-client`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(pve): verified connection and sign-in with a second factor`

---

### Task 3: Proxmox client, machines, metrics and tasks

**Files:**
- Create: `crates/pve-client/src/{guests,metrics,tasks,console}.rs`
- Test: `crates/pve-client/tests/guests.rs`

**Interfaces:**
- Consumes: `PveClient`, `Ticket`, `PveError`.
- Produces (every method takes `&Ticket`):
```rust
pub enum GuestKind { Lxc, Qemu }
pub struct GuestRef { pub node: String, pub kind: GuestKind, pub vmid: u32 }
pub struct Guest { pub id: GuestRef, pub name: String, pub running: bool, pub cpu: f64, pub cores: f64,
    pub mem: u64, pub mem_max: u64, pub disk: Option<u64>, pub disk_max: u64, pub uptime: u64, pub template: bool }
pub struct Storage { pub node: String, pub name: String, pub used: u64, pub total: u64, pub active: bool }
pub struct Node { pub name: String, pub online: bool, pub cpu: f64, pub threads: u32, pub mem: u64, pub mem_max: u64, pub uptime: u64, pub version: String }
pub struct GuestDetail { pub ip: Option<String>, pub os: String, pub storage: Option<String>, pub onboot: bool }
pub struct Sample { pub time: i64, pub cpu: Option<f64>, pub mem: Option<f64>, pub net_in: Option<f64>, pub net_out: Option<f64> }
pub enum PowerAction { Start, Shutdown, Reboot, Stop }
pub struct TaskStatus { pub running: bool, pub ok: Option<bool>, pub message: Option<String> }
async fn resources(..) -> Result<(Vec<Node>, Vec<Guest>, Vec<Storage>), PveError>
async fn guest_detail(.., &GuestRef) -> Result<GuestDetail, PveError>
async fn guest_history / node_history(..) -> Result<Vec<Sample>, PveError>   // last 24 h
async fn power(.., &GuestRef, PowerAction) -> Result<Upid, PveError>
async fn task_status(.., &Upid) -> Result<TaskStatus, PveError>
async fn open_console(.., &GuestRef) -> Result<ConsoleTicket, PveError>      // termproxy (LXC) or vncproxy (VM)
async fn console_socket(.., &GuestRef, &ConsoleTicket) -> Result<WsStream, PveError>
```

- [ ] **Step 1:** Write the tests:
  - `resources_are_typed`: the mock returns 1 node, 3 machines and 2 storages with the expected values.
  - `qemu_disk_usage_is_unknown`: a VM with `disk: 0` yields `disk == None`; a container with usage yields `Some`.
  - `viewer_sees_only_allowed`: `viewer@pve` gets only machine 201.
  - `history_keeps_gaps`: a sample without `cpu` becomes `None`, not zero.
  - `stopped_guest_has_no_ip`: `ip == None`, without an error.
  - `vm_without_agent_has_no_ip`: a guest agent error also yields `None`.
  - `shutdown_sends_csrf`: the mock refuses a `POST` without the `CSRFPreventionToken` header.
- [ ] **Step 2:** Run: `cargo test -p pve-client`. Expected: FAIL in the new tests.
- [ ] **Step 3:** Implement. `resources` uses one call to `/cluster/resources`, and the version comes from `/version`. A container's address comes from `/interfaces`; a VM's, from the guest agent.
- [ ] **Step 4:** Run: `cargo test -p pve-client`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(pve): guests, metrics, tasks and console`

---

### Task 4: Protocol and root service

**Files:**
- Create: `crates/protocol/src/lib.rs`, `crates/helper/src/{main,server,ops}.rs`
- Test: `crates/helper/tests/server.rs`

**Interfaces:**
- Consumes: `PveClient::permissions`.
- Produces:
```rust
#[serde(tag = "op", deny_unknown_fields)]
pub enum Request { Status, ProxmoxCertificate, LegacySnapshot { auth: TicketWire } }
pub enum Response { Status { version: String }, Certificate { leaf_der: Vec<u8> }, Legacy(LegacyData), Error { code: HelperError } }
pub enum HelperError { Forbidden, BadRequest, NotInstalled, UnsupportedSchema, Internal }
pub struct HelperClient; // HelperClient::new(path: PathBuf); async fn call(&self, Request) -> Result<Response, io::Error>
```
- Frame: big-endian `u32` length followed by JSON. Requests up to 64 KiB, responses up to 8 MiB.
- `LegacyData` starts empty here and is filled in task 6.

- [ ] **Step 1:** Write the tests:
  - `status_works`.
  - `rejects_other_uid`: a server configured with another uid closes the connection without answering.
  - `rejects_unknown_operation`: `{"op":"Exec"}` yields `BadRequest`.
  - `rejects_oversized_frame`: a declared length of 1 GiB closes the connection without allocating.
  - `legacy_requires_admin`: a `viewer@pve` ticket and an invalid ticket yield `Forbidden`.
  - `slow_client_times_out`: a client that does not finish the frame is disconnected after 5 s.
- [ ] **Step 2:** Run: `cargo test -p helper`. Expected: FAIL.
- [ ] **Step 3:** Implement. The uid comes from `UnixStream::peer_cred()`. The certificate comes from `/etc/pve/local/pveproxy-ssl.pem` if it exists; otherwise from `/etc/pve/local/pve-ssl.pem`. `LegacySnapshot` confirms `Sys.Modify` on `/` with the received ticket **before** any read.
- [ ] **Step 4:** Run: `cargo test -p helper`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(helper): root service with a closed set of operations`

---

### Task 5: Reading and reporting on WG Manager

**Files:**
- Create: `crates/legacy/src/{lib,reader,nat,report}.rs`, `crates/legacy/tests/fixtures/schema_v2.sql`
- Test: `crates/legacy/tests/report.rs`

**Interfaces:**
- Produces:
```rust
pub fn snapshot(source: &Path, dest: &Path) -> Result<(), LegacyError>;   // SQLite backup, source read-only
pub fn read(db: &Path) -> Result<LegacyData, LegacyError>;                // UnsupportedSchema if a table or column is missing
pub fn parse_nat(iptables_save: &str) -> Vec<HostRule>;                   // DNAT only; `managed` = WGM-PRE chain
pub fn report(data: &LegacyData, guests: &[KnownGuest]) -> MigrationReport;
pub struct MigrationReport { pub counts: BTreeMap<Entity, Count>, pub issues: Vec<Issue> }
pub struct Count { pub total: u32, pub ready: u32 }
pub enum Issue {
    DisabledButActiveOnHost { port: u16, protocol: Proto },
    HostRuleWithoutRecord { port: u16, protocol: Proto, target: String },
    UnknownTarget { port: u16, target: String },
    TunnelWithoutGuest { name: String },
    GuestMissing { vmid: u32, name: String },
    MissingSecret { entity: Entity, name: String },
}
```
- Secrets become a `bool` ("present") as they are read and do not exist in `LegacyData`.

- [ ] **Step 1:** Create `schema_v2.sql` from `backend/database.py` on the `feature/v2-redesign` branch, with every table.
- [ ] **Step 2:** Write the tests:
  - `counts_match`: a database with 2 VPS, 17 rules, 6 containers, 5 tunnels, 8 routes and 1 credential returns those totals.
  - one test for each `Issue` variant, with exactly one expected item.
  - `both_protocol_matches_tcp_and_udp`: a disabled `both` rule active on the host over TCP and UDP produces 2 items.
  - `source_is_untouched`: the original file's hash is the same before and after, with the database open in another process.
  - `unknown_schema_is_refused`: a database without `port_rules.mode` yields `UnsupportedSchema`.
  - `secrets_never_leave`: a sentinel value in the secret fields does not appear in the `LegacyData` JSON.
- [ ] **Step 3:** Run: `cargo test -p legacy`. Expected: FAIL.
- [ ] **Step 4:** Implement the four functions.
- [ ] **Step 5:** Run: `cargo test -p legacy`. Expected: PASS.
- [ ] **Step 6:** Commit: `feat(legacy): read WG Manager data and report on migration`

---

### Task 6: Connect the reader to the root service

**Files:**
- Modify: `crates/helper/src/ops.rs`, `crates/protocol/src/lib.rs`
- Test: `crates/helper/tests/legacy.rs`

**Interfaces:**
- Consumes: `legacy::{snapshot, read, parse_nat}`.
- Produces: a complete `Response::Legacy(LegacyData)`.

- [ ] **Step 1:** Write the tests:
  - `returns_data_and_host_rules`: with a sample database and a simulated `iptables-save`, returns both.
  - `missing_install_is_not_an_error`: without the database, answers `NotInstalled`.
  - `snapshot_is_removed`: the temporary folder is empty after success and after failure.
- [ ] **Step 2:** Run: `cargo test -p helper`. Expected: FAIL.
- [ ] **Step 3:** Implement. The database path comes only from the helper's configuration (default `/opt/wg-proxy-manager/data.db`), never from the request. The command is `/usr/sbin/iptables-save -t nat`, without a shell.
- [ ] **Step 4:** Run: `cargo test -p helper`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(helper): read WG Manager data`

---

### Task 7: Web server, session and protections

**Files:**
- Create: `crates/web/src/{main,config,state,session,error,security,db,assets}.rs`, `crates/web/src/routes/auth.rs`
- Test: `crates/web/tests/{auth,security}.rs`

**Interfaces:**
- Consumes: `PveClient`, `HelperClient`.
- Produces:
```rust
pub struct Config { pub listen: SocketAddr, pub origin: Option<Url>, pub tls_cert: PathBuf, pub tls_key: PathBuf,
    pub pve_url: Url, pub helper_socket: PathBuf, pub data_dir: PathBuf }      // TOML in /etc/proxhaven/config.toml
pub struct CurrentUser { pub userid: String, pub ticket: Ticket, pub session: SessionId } // Axum extractor
pub struct ApiError { pub status: StatusCode, pub code: &'static str, pub detail: Option<String> }
```
- Routes: `GET /api/auth/realms`, `POST /api/auth/login`, `POST /api/auth/totp`, `POST /api/auth/logout`, `GET /api/auth/me` → `{userid, csrf, language, capabilities}`.
- Codes: `auth.invalid`, `auth.totp_invalid`, `auth.rate_limited`, `auth.expired`, `csrf.invalid`, `pve.unreachable`, `pve.forbidden`, `pve.certificate`, `pve.error`, `guest.not_found`, `task.busy`, `internal`.

- [ ] **Step 1:** Write the tests:
  - `cookie_flags`: cookie `__Host-proxhaven` with `HttpOnly`, `Secure`, `SameSite=Strict` and `Path=/`.
  - `session_id_changes_after_login` and `logout_invalidates_session`.
  - `ninth_failure_is_limited`: the ninth attempt within 10 minutes gets 429 and `auth.rate_limited`, both from the same address and for the same account from different addresses.
  - `post_without_csrf_is_403`.
  - `idle_session_expires` at 1 h and `absolute_limit` at 8 h, with a simulated clock. Automatic requests (`/api/live`) do not count as activity.
  - `ticket_is_renewed`: after 1 h of use, the ticket is renewed exactly once, even with 10 simultaneous requests.
  - `renew_failure_ends_session`: a 401 response with `auth.expired`.
  - `security_headers`: CSP `default-src 'self'` with `frame-ancestors 'none'`, `nosniff` and `no-referrer`.
  - `unknown_api_route_is_json_404`.
  - `logs_have_no_password`: a sentinel password does not appear in the log output.
- [ ] **Step 2:** Run: `cargo test -p web`. Expected: FAIL.
- [ ] **Step 3:** Implement. Sessions live only in memory, with 256 random bits. At start, the Proxmox certificate is requested from the helper; on `CertificateMismatch`, it is requested again once. Without TLS files, generate a certificate in `data_dir`, with the key in mode 600.
- [ ] **Step 4:** Run: `cargo test -p web`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(web): login, sessions and protections`

---

### Task 8: Panel API, machines and actions

**Files:**
- Create: `crates/web/src/routes/{overview,guests,tasks,migration,prefs}.rs`
- Modify: `crates/web/src/db.rs`
- Test: `crates/web/tests/{overview,guests,migration}.rs`

**Interfaces:**
- Consumes: the methods from task 3, `legacy::report`, `CurrentUser`.
- Produces:
  - `GET /api/overview` → `{nodes, guests, storages, alerts, external | null, at}`
  - `GET /api/guests/{node}/{kind}/{vmid}` → `{guest, detail, storages, can: {power, console}}`
  - `GET /api/nodes/{node}/history` and `GET /api/guests/{node}/{kind}/{vmid}/history` → up to 288 samples
  - `POST /api/guests/{node}/{kind}/{vmid}/power` `{action}` → `{task}`
  - `GET /api/tasks/{id}` → `TaskStatus`
  - `GET /api/migration` → `MigrationReport`
  - `PUT /api/prefs` `{language}`
- Alerts: `{code, subject, value}`, with codes `guest.disk_high`, `storage.high`, `guest.should_run` and `migration.issues`.
- Tables: `prefs(userid PRIMARY KEY, language)` and `audit(id, at, userid, ip, action, target, result)`.

- [ ] **Step 1:** Write the tests:
  - `disk_alert_starts_at_80`: 80% raises an alert and 79.9% does not.
  - `unknown_disk_has_no_alert` and `empty_storage_does_not_panic` (total 0).
  - `should_run_alert`: `onboot` and stopped raises an alert; templates are ignored.
  - `viewer_gets_no_external_access`: `external` is `null` and `/api/migration` answers 403.
  - `viewer_cannot_power`: 403 `pve.forbidden`, and the attempt is in the audit log.
  - `double_shutdown_runs_once`: two simultaneous requests create one task and one `task.busy`.
  - `removed_guest_is_404`: `guest.not_found`.
  - `invalid_language_is_rejected`: `fr` yields 422.
  - `audit_records_result`: user, target and result are recorded after the task ends, even with the browser closed.
- [ ] **Step 2:** Run: `cargo test -p web`. Expected: FAIL.
- [ ] **Step 3:** Implement. The link between a machine and its external access uses `vmid` and, failing that, the target address. The helper is queried at most every 60 s per user.
- [ ] **Step 4:** Run: `cargo test -p web`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(web): dashboard, guests, actions and migration simulation`

---

### Task 9: Live data

**Files:**
- Create: `crates/web/src/live.rs`
- Test: `crates/web/tests/live.rs`

**Interfaces:**
- Produces: `GET /api/live` (SSE) with events `overview` (same format as `/api/overview`), `stale` `{since}` and `expired`.

- [ ] **Step 1:** Write the tests, with a simulated clock:
  - `polls_every_5s_only_with_listeners`: without listeners, no calls to the mock.
  - `two_tabs_share_one_poll`: the same session with two tabs creates one query per cycle.
  - `users_never_share_data`: `viewer@pve` never receives a machine other than 201, with `admin@pve` connected at the same time.
  - `recovers_after_outage`: the mock going down produces `stale` once, retries at 5, 10, 20 and at most 60 s, and `overview` when it comes back.
  - `logout_closes_stream`.
- [ ] **Step 2:** Run: `cargo test -p web --test live`. Expected: FAIL.
- [ ] **Step 3:** Implement one task per session, with a `watch` channel, ended when the last listener leaves.
- [ ] **Step 4:** Run: `cargo test -p web --test live`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(web): live updates`

---

### Task 10: Console

**Files:**
- Create: `crates/web/src/routes/console.rs`
- Test: `crates/web/tests/console.rs`

**Interfaces:**
- Consumes: `open_console`, `console_socket`.
- Produces: `POST /api/guests/{node}/{kind}/{vmid}/console` → `{id, type: "term" | "vnc", password?}`; `GET /api/console/{id}` (WebSocket).

- [ ] **Step 1:** Write the tests:
  - `rejects_foreign_origin`: 403.
  - `id_is_single_use_and_expires`: a second use and use after 30 s are refused.
  - `id_belongs_to_session`: another session gets 403.
  - `term_roundtrip`: text sent comes back through the mock, in both directions.
  - `logout_closes_console`.
  - `typing_counts_as_activity`: the session does not expire while there is typing.
- [ ] **Step 2:** Run: `cargo test -p web --test console`. Expected: FAIL.
- [ ] **Step 3:** Implement. For containers, the server performs the termproxy authentication (`user:ticket\n`, expects `OK`) and the browser never sees the ticket. For VMs, use `websocket=1` and `generate-password=1` and return only the temporary password.
- [ ] **Step 4:** Run: `cargo test -p web --test console`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(web): container and VM consoles`

---

### Task 11: Interface, base, languages and sign-in

**Files:**
- Create: `frontend/` (Vite + React + TypeScript), `src/api/client.ts`, `src/i18n/{index.ts,pt-BR.json,en.json,es.json}`, `src/i18n/format.ts`, `src/ui/`, `src/Layout.tsx`, `src/pages/Login.tsx`
- Modify: `.github/workflows/ci.yml`
- Test: `frontend/src/**/*.test.ts(x)`

**Interfaces:**
- Produces: a typed `api.<route>()` that throws `ApiError {code, detail}`; `useT()`; `fmt.bytes(n)`, `fmt.percent(n | null)`, `fmt.duration(s)`, `fmt.time(ts)`; `<Card>`, `<Ring>`, `<Button>`, `<Badge>`, `<Confirm>`.

- [ ] **Step 1:** Write the tests (Vitest):
  - `same_keys_in_all_languages`: identical key sets, including plurals, and no empty value.
  - `every_error_code_is_translated`: every code from task 7 exists in all three.
  - `detects_language`: `pt-PT` → `pt-BR`, `es-MX` → `es`, `fr` → `en`.
  - `formats_by_language`: 15,4% in `pt-BR` and `es`, 15.4% in `en`; `fmt.percent(null)` → `–`.
  - `expired_session_returns_to_page`: after `auth.expired` and a new sign-in, returns to the previous route.
  - `login_asks_totp_only_when_needed`.
- [ ] **Step 2:** Run: `npm test --prefix frontend`. Expected: FAIL.
- [ ] **Step 3:** Implement following the prototype. Inter font embedded. A lint rule forbids loose text in JSX. Only Dashboard, Machines and Migration appear in the menu.
- [ ] **Step 4:** Run: `npm test --prefix frontend && npm run build --prefix frontend`. Expected: PASS and `dist/` generated.
- [ ] **Step 5:** Commit: `feat(ui): interface base, languages and login`

---

### Task 12: Dashboard and machine page

**Files:**
- Create: `frontend/src/pages/{Home,Guest}.tsx`, `frontend/src/charts/{Area,Bars,Spark}.tsx`, `frontend/src/api/live.ts`
- Test: `frontend/src/pages/*.test.tsx`, `frontend/src/charts/*.test.tsx`

**Interfaces:**
- Consumes: `/api/overview`, `/api/live`, history and the components from task 11.
- Produces: `useOverview()` → `{data, staleSince}`; `<Area points color format label />`, with `points: {t: number, v: number | null}[]`.

- [ ] **Step 1:** Write the tests:
  - `gap_breaks_the_line`: a `null` point interrupts the stroke.
  - `hover_and_keyboard_show_value`: mouse and arrow keys show value and time.
  - `stale_banner`: with `staleSince`, shows the last data and its time.
  - `removed_guest_message`: message and a back button.
  - `hides_external_card` when `external` is `null`.
  - `html_in_name_is_text`: a machine named `<img src=x>` shows as text.
  - `chart_has_table_view`: the same values available as a table for screen readers.
- [ ] **Step 2:** Run: `npm test --prefix frontend`. Expected: FAIL.
- [ ] **Step 3:** Implement both screens. Charts are custom SVG. Processor and network start at zero; memory uses an unfilled line with its scale labeled.
- [ ] **Step 4:** Run: `npm test --prefix frontend`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(ui): dashboard and machine screen`

---

### Task 13: Actions, console and migration in the interface

**Files:**
- Create: `frontend/src/pages/{Console,Migration}.tsx`
- Modify: `frontend/src/pages/Guest.tsx`
- Test: `frontend/src/pages/{actions,migration}.test.tsx`

**Interfaces:**
- Consumes: the routes from tasks 8 and 10.

- [ ] **Step 1:** Write the tests:
  - `confirm_names_the_guest`: shut down, reboot and force stop name the machine; start asks for no confirmation.
  - `force_stop_warns`: the text warns about possible data loss.
  - `buttons_follow_permissions`: without `can.power`, the buttons do not appear.
  - `task_failure_shows_detail`: translated code and Proxmox's original message in the details.
  - `migration_lists_every_issue`: all six `Issue` variants have text in the three languages.
- [ ] **Step 2:** Run: `npm test --prefix frontend`. Expected: FAIL.
- [ ] **Step 3:** Implement. xterm.js for containers and noVNC for VMs, loaded only when the console opens. A lost connection offers "Reconnect".
- [ ] **Step 4:** Run: `npm test --prefix frontend`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(ui): actions, console and migration simulation`

---

### Task 14: End-to-end tests

**Files:**
- Create: `e2e/playwright.config.ts`, `e2e/tests/{login,guests,console,a11y}.spec.ts`, `e2e/run.sh`
- Modify: `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: the `pve-mock`, `proxhaven-helper` and `proxhaven-web` binaries.

- [ ] **Step 1:** Write the scenarios, run in `pt-BR`, `en` and `es`, at 1440 and 390 px wide:
  - sign-in with and without a second factor;
  - shut down and start a machine, with its state changing on screen;
  - type in the console and see the response;
  - use the machine page with the keyboard only;
  - no serious axe violation and no horizontal page scrolling.
- [ ] **Step 2:** Create `run.sh`, which starts the three processes on free ports with temporary data and stops them at the end.
- [ ] **Step 3:** Run: `e2e/run.sh`. Expected: all pass.
- [ ] **Step 4:** Commit: `test: complete flows in all three languages`

---

### Task 15: Package and installation

**Files:**
- Create: `packaging/*`, `.github/workflows/release.yml`
- Modify: `crates/web/Cargo.toml` (the `package.metadata.deb` section), `README.md`

**Interfaces:**
- Produces: `proxhaven_<version>_amd64.deb` and `SHA256SUMS`, attached to the release when there is a `v*` tag; the `proxhaven-setup` command.

- [ ] **Step 1:** Create the systemd units. Both with `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp`, `RestrictAddressFamilies` and `SystemCallFilter=@system-service`. The web runs as `proxhaven`, with no capability at all. The helper has `ReadOnlyPaths=/etc/pve /opt/wg-proxy-manager` and only the capabilities reading NAT requires, confirmed by a test.
- [ ] **Step 2:** Create `proxhaven-setup`: lists the server's addresses, suggests the Tailscale one if there is one, requires confirmation to listen on every interface, writes `config.toml` and starts the services. The package does **not** start the web service before that.
- [ ] **Step 3:** Create `postinst` and `prerm`: system user, database backup before upgrading, and removal that keeps `/var/lib/proxhaven` (only `purge` deletes).
- [ ] **Step 4:** In CI, on `debian:trixie`: build the package, install it, check `systemd-analyze verify`, reinstall over it keeping the data, and remove it. Run: the `package` job. Expected: PASS.
- [ ] **Step 5:** Commit: `build: Debian package and installer`

---

### Task 16: Validation on the real server

Each step that changes something on the server requires the user's authorization at the time.

- [ ] **Step 1:** Ask for authorization to install the package. First record the state: active services, NAT rules and the hash of WG Manager's database.
- [ ] **Step 2:** Install and run `proxhaven-setup` on the address the user chooses.
- [ ] **Step 3:** The user signs in with their own account. Compare the data with the official panel.
- [ ] **Step 4:** Open the migration preview and compare it with section 8 of the design.
- [ ] **Step 5:** Ask the user for a test machine. Shut it down, start it and open its console. Also test the VM console, if they authorize starting it.
- [ ] **Step 6:** Create a limited account with the user, or use the one they choose, and check that it sees the same as in the official panel.
- [ ] **Step 7:** Measure memory at rest: `systemctl show -p MemoryCurrent proxhaven-web proxhaven-helper`. Target: a total below 50 MB.
- [ ] **Step 8:** Repeat the records from step 1. Expected: NAT and hash unchanged, official panel and WG Manager running.
- [ ] **Step 9:** Record the results in `docs/validation-delivery-1.md`, without addresses or domain names. Commit: `docs: record the delivery 1 validation`

## Design coverage

| Design section | Tasks |
|---|---|
| 2. Goals | 8, 10, 12, 13 |
| 4. Architecture | 1, 4, 7 |
| 5. Security | 2, 4, 7, 8, 10, 15 |
| 6. Interface and languages | 11, 12, 13, 14 |
| 7. Live data | 9, 12 |
| 8. Migration preview | 5, 6, 8, 13 |
| 9. Installation | 15 |
| 10 and 11. Tests and criteria | 14, 16 |
