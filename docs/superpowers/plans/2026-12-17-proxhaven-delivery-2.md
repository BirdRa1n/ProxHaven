# ProxHaven, delivery 2: implementation plan

> [!NOTE]
> **Historical plan.** Delivery 2 is complete and shipped as `0.2.0`; checkboxes were not updated as tasks finished. Some details changed during implementation: the master key lives at `/var/lib/proxhaven-helper/network.key`, and the web API has two routes instead of the list in task 12 (see "Common contract"). The code and the [networking guide](../../networking.md) describe the current state.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Manage VPS, WireGuard, ports and Cloudflare from ProxHaven and take over, with a guaranteed way back, what WG Manager owns today.

**Architecture:** The helper (root) becomes the owner of the network: it keeps the registry and secrets in its own database and runs a closed list of operations on the server, on the VPS (over `ssh`) and against the Cloudflare API. Rule generation and parsing live in a pure crate, `network`. The web part only relays requests, with the user's ticket, and shows the result.

**Tech Stack:** delivery 1's, plus `aes-gcm`, `x25519-dalek` and `base64`; the system's `ssh`, `iptables`, `wg` and `systemd-run`; `ip netns` in the tests with real traffic.

**Spec:** [2026-12-17-proxhaven-delivery-2-design.md](../specs/2026-12-17-proxhaven-delivery-2-design.md)

## Global Constraints

- Branch `proxhaven`. Nothing goes to `main` without an explicit request. Commits in English, without co-authorship.
- Delivery 1's constraints still apply: `unsafe_code = "forbid"`, Clippy without warnings, `{"code", "detail"}` errors, languages `pt-BR`, `en` and `es` with the same keys, fictional test data (`192.0.2.0/24`, `198.51.100.0/24`, `203.0.113.0/24`).
- No automated test touches the real server, the VPS or Cloudflare. Every real action asks for authorization at the time.
- Chains: `PXH-PRE`, `PXH-POST` (nat) and `PXH-FWD` (filter). Each rule's comment: `pxh:<id>`. Third-party rules are never changed, except in a confirmed leftover removal.
- No socket request carries a command, path or script fragment. User text goes through the validated types of task 1.
- Every network operation, reads included, requires `Sys.Modify` on `/`, checked by the helper with Proxmox.
- **One owner at a time:** while WG Manager is installed and no switch has completed, the network area is read-only, except for the switch steps. The same applies after "Back to WG Manager". Code `network.legacy_active`.
- Secrets: AES-256-GCM, key in `/etc/proxhaven/helper.key` (`root:root 0600`), database in `/var/lib/proxhaven-helper/network.db` (folder `0700`). Never in a log, error, response or process argument. Single exception: a new peer's configuration, shown once.
- Timings: automatic rollback 120 s; "Back to WG Manager" 30 days; address checked every 30 s, with 2 matching readings; contact after rotating keys 30 s.
- Memory target: both services below 50 MB at rest.

## Review Focus

1. **Browser closed during the switch confirmation**: the machine rolls back on its own, and the screen says so when reopened. Task 11.
2. **VPS without `systemd-run` or with the schedule refused**: the switch does not even start. Task 11.
3. **The address of a stopped machine now belongs to another device**: the rule must not follow the address or point to the intruder without a warning. Task 6.
4. **A port covered by an old rule with a list or range (`--dports 8010,8011`, `8000:8100`)**: counts as taken. Task 5.
5. **Cloudflare token without DNS permission**: the tunnel changes but DNS does not; show what is missing and allow retrying without duplicating. Task 9.

## Common contract

The types exchanged between helper, web and interface are in `crates/protocol/src/network.rs` and `crates/network/src/types.rs`, and **take precedence over the sketches in the tasks**. The web API has only two routes: `GET /api/network` (returns `NetworkView`) and `POST /api/network` (receives `NetworkRequest`, with the revision in the body, and returns `NetReply`). They replace the route list and the `If-Match` of task 12. The Cloudflare client lives in its own crate, `cloudflare`.

## File structure

```
crates/network/src/   lib.rs  types.rs  rules.rs  state.rs  wg.rs        pure, no I/O
crates/helper/src/
  auth.rs             administrator check (moved out of ops.rs)
  run.rs              Runner: server and ssh
  vault.rs  store.rs  secrets and database
  net/                mod.rs  ports.rs  follow.rs  vps.rs  guests.rs  cloudflare.rs  import.rs  takeover.rs
crates/legacy/src/    secrets.rs (reading with secrets, for the helper only)
crates/lab/           tests with real traffic in isolated networks
crates/web/src/routes/network.rs
frontend/src/pages/network/  Ports.tsx  PortForm.tsx  Vps.tsx  VpsDetail.tsx  Cloudflare.tsx  Takeover.tsx
packaging/proxhaven-guest-task@.service   packaging/guest-tasks/{wireguard,cloudflared}.sh
```

---

### Task 1: Network types and rules

**Files:** Create `crates/network/{Cargo.toml,src/lib.rs,src/types.rs,src/rules.rs,src/state.rs}`, `crates/network/tests/{types,rules,state}.rs`, `crates/network/tests/fixtures/{host_legacy.txt,vps_nft.txt}`. Modify `Cargo.toml`.

**Interfaces — Produces:**
```rust
// Built only with TryFrom<String>; serde goes through the same validation.
pub struct Name(String);      // 1..=60, no control characters
pub struct Iface(String);     // ^[a-zA-Z0-9_.-]{1,15}$, does not start with '-'
pub struct Hostname(String);  // domain or IPv4, up to 253, does not start with '-'
pub struct WgKey(String);     // base64 of 32 bytes
pub struct PortNumber(NonZeroU16);
pub enum Protocol { Tcp, Udp, Both }          // fn each(self) -> &'static [Proto]
pub enum Path { Direct, Host }
pub struct Forward { pub id: i64, pub port: PortNumber, pub protocol: Protocol, pub path: Path,
                     pub target: Ipv4Addr, pub target_port: PortNumber, pub enabled: bool }
pub struct VpsNet { pub public: Iface, pub wg: Iface, pub gateway: Option<Ipv4Addr> }
pub struct HostNet { pub wg: Iface, pub lan: Iface }
pub struct Chains { pub pre: Vec<String>, pub post: Vec<String>, pub forward: Vec<String> }
pub fn vps_chains(rules: &[Forward], net: &VpsNet) -> Chains;
pub fn host_chains(rules: &[(Forward, HostNet)]) -> Chains;
/// Input for `iptables-restore --noflush`: recreates the content of the three chains.
pub fn restore_input(chains: &Chains) -> String;

pub enum RuleState { Active, Partial, Missing, Disabled }
pub struct Snapshot { /* chains, hooks, third-party DNAT */ }
impl Snapshot {
    pub fn parse(iptables_save: &str) -> Self;               // nat and filter
    pub fn state_of(&self, expected: &Chains, id: i64, enabled: bool) -> RuleState;
    pub fn unexpected(&self, expected: &Chains) -> Vec<i64>; // `pxh:` ids that should not exist
    pub fn foreign(&self) -> &[ForeignRule];                 // { line, iface, protocol, ports: Vec<RangeInclusive<u16>>, target }
}
```

- [ ] **Step 1:** Tests in `types.rs`: each type refuses empty, `-o x`, `a\nb`, `a;b`, `$(x)`, over the limit; `Hostname` accepts `vps.example.com` and `203.0.113.5`; `serde_json` refuses the same values.
- [ ] **Step 2:** Tests in `rules.rs`, comparing the whole generated text:
  - direct: the VPS gets `-A PXH-PRE -i ens3 -p udp -m udp --dport 8010 -m comment --comment "pxh:15" -j DNAT --to-destination 192.0.2.5:8010`, plus `MASQUERADE` in `PXH-POST` and `ACCEPT` in `PXH-FWD`;
  - through the server: the VPS points to `gateway:public_port`; the server, to `target:target_port`;
  - `Both` produces two lines per chain; disabled produces none; `PXH-FWD` always starts with `RELATED,ESTABLISHED`;
  - `Host` without `gateway` produces no line, and `state_of` returns `Missing`.
- [ ] **Step 3:** Tests in `state.rs` with the two real anonymized outputs (legacy and `nf_tables` modes, with and without quotes in comments): active, partial, missing, missing hook → `Missing`; `foreign()` reads `--dport`, `--dports 8010,8011` and `8000:8100`, and ignores the `WGM-*`, `DOCKER` and `ts-*` chains.
- [ ] **Step 4:** Run `cargo test -p network` — Expected: FAIL (does not compile). Implement. Run again — Expected: PASS.
- [ ] **Step 5:** Commit: `feat(network): add validated types and firewall rules`

### Task 2: Running on the server and the VPS

**Files:** Create `crates/helper/src/run.rs`, `crates/helper/tests/run.rs`. Modify `crates/helper/src/lib.rs`.

**Interfaces — Produces:**
```rust
pub struct Output { pub code: i32, pub stdout: String, pub stderr: String }
pub enum RunError { Unreachable, HostKeyChanged, HostKeyUnknown { key: String }, Denied, Timeout, Failed(Output) }
/// Fixed scripts, chosen by variant; parameters only through task 1's types, as environment variables on stdin.
pub enum Script { ReadState, ApplyChains(Chains), Persist, /* extended in tasks 7 and 11 */ }
pub trait Runner: Send + Sync { async fn run(&self, script: &Script, limit: Duration) -> Result<Output, RunError>; }
pub struct Local { pub shell: PathBuf }
pub struct Ssh { pub program: PathBuf, pub host: Hostname, pub port: PortNumber, pub user: Iface,
                 pub key: Secret, pub host_key: Option<String>, pub runtime_dir: PathBuf }
```
`Secret` is the one from `pve-client`. `ssh` uses `-F /dev/null -T -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=<temporary> -o ConnectTimeout=10 -- <host> sudo -n /bin/bash -s`, with the script on stdin. The key and `known_hosts` live in `/run/proxhaven-helper` (`0700`), in `0600` files deleted at the end.

- [ ] **Step 1:** Tests with a fake `ssh` (a script that records arguments and stdin): the key does not appear in the arguments; the key file is `0600` while in use and does not exist afterwards, also on error and timeout; changed identity → `HostKeyChanged`; no identity → `HostKeyUnknown`, without running the script.
- [ ] **Step 2:** Test of `ReadState` with `Local`: returns `iptables-save`, ports in use (`ss -Htulnp`), `wg show all dump` **without the private key** (the interface line removed by the script itself) and `ip_forward`.
- [ ] **Step 3:** `cargo test -p helper --test run` — FAIL, implement, PASS.
- [ ] **Step 4:** Commit: `feat(helper): run fixed scripts locally and over ssh`

### Task 3: Secrets and the helper database

**Files:** Create `crates/helper/src/{vault.rs,store.rs}`, `crates/helper/tests/store.rs`.

**Interfaces — Produces:**
```rust
impl Vault { pub fn open(key_file: &Path) -> Result<Self, VaultError>;   // creates 0600 if missing AND the database is new
             pub fn seal(&self, owner: &str, plain: &Secret) -> Vec<u8>; // random nonce ‖ ciphertext; `owner` authenticated
             pub fn open_sealed(&self, owner: &str, sealed: &[u8]) -> Result<Secret, VaultError>; }
pub struct Store;  // SQLite, migrations by user_version as in web/src/db.rs
// tables: meta(revision), vps, peers, forwards, cf_accounts, cf_tunnels, cf_routes, audit, takeover
impl Store { pub fn open(dir: &Path, vault: Vault) -> Result<Self, StoreError>;
             pub fn revision(&self) -> u64;
             /// Refuses with `Stale` if `expected` is not the current revision; bumps the revision on commit.
             pub fn change<T>(&self, expected: u64, f: impl FnOnce(&Transaction) -> Result<T, StoreError>) -> Result<T, StoreError>;
             pub fn audit(&self, user: &str, action: &str, target: &str, result: &str); }
```
`owner` is `"<table>:<id>:<field>"`: a secret copied to another row does not open.

- [ ] **Step 1:** Tests: round trip; one changed byte or a different `owner` fails; a lost key with an existing database is a clear error and does **not** create another; the database file does not contain the secret in plain text; `0600`/`0700` permissions; `change` with an old revision → `Stale` and nothing written; the types' `Debug` does not show secrets.
- [ ] **Step 2:** FAIL, implement, PASS. Commit: `feat(helper): add encrypted network store`

### Task 4: Network requests on the socket

**Files:** Create `crates/helper/src/auth.rs`, `crates/helper/src/net/mod.rs`, `crates/helper/tests/network.rs`. Modify `crates/protocol/src/lib.rs`, `crates/helper/src/{lib,main,ops,server}.rs`.

**Interfaces — Produces:**
```rust
Request::Network { auth: TicketWire, revision: Option<u64>, op: NetOp }   // closed enum, deny_unknown_fields
Response::Network(NetReply)
pub enum NetOp { Show, /* Ports: */ SaveForward(ForwardInput), RemoveForward { id: i64 }, Reapply { vps: Option<i64> }, /* tasks 7 to 11 */ }
pub struct NetworkView { pub revision: u64, pub vps: Vec<VpsView>, pub forwards: Vec<ForwardView>, pub accounts: Vec<AccountView>,
                         pub tunnels: Vec<TunnelView>, pub takeover: TakeoverView }   // no secrets, only `has_*`
HelperError += Stale, Unreachable, HostKeyChanged, Conflict, Busy, LegacyActive
Response::Error { code, detail: Option<String> }
```
`CALL_TIMEOUT` now depends on the operation: 30 s, or 180 s for those that install or swap. `Config` gains `state_dir`, `key_file`, `runtime_dir`, `ssh_program`, `cloudflare_url`.

- [ ] **Step 1:** Tests: a user without `Sys.Modify` gets `Forbidden` on **every** `NetOp` variant (the test walks the list and fails if a new variant is missing from it); unknown field → `BadRequest`; `Show` on a new database returns empty lists; no response contains the stored secrets; two simultaneous changes with the same revision → one `Stale`; every change produces an audit line, refused ones included; with WG Manager installed and no completed switch, every change outside the switch → `LegacyActive`.
- [ ] **Step 2:** FAIL, implement (changes queued by a `tokio::sync::Mutex`), PASS. Commit: `feat(helper): add the network protocol`

### Task 5: Ports

**Files:** Create `crates/helper/src/net/ports.rs`, `crates/helper/tests/ports.rs`, `crates/lab/{Cargo.toml,tests/traffic.rs,setup.sh}`. Modify `.github/workflows/ci.yml`.

**Interfaces**
- Consumes: `vps_chains`, `host_chains`, `Snapshot`, `Runner`, `Store::change`.
- Produces:
```rust
pub struct ForwardInput { pub id: Option<i64>, pub vps: i64, pub port: PortNumber, pub protocol: Protocol,
    pub target: Target, pub target_port: PortNumber, pub path: Option<Path>, pub description: Option<Name>, pub enabled: bool }
pub enum Target { Guest { vmid: u32 }, Address { ip: Ipv4Addr } }
pub struct ForwardView { /* fields above */ pub address: Ipv4Addr, pub path: Path, pub on_vps: Seen, pub on_host: Option<Seen>, pub reach: Reach }
pub enum Seen { State(RuleState), NoAnswer }
pub enum Reach { Open, Closed, NotTestable, Untested }
pub async fn apply(ctx: &Net, vps: i64) -> Result<(), NetError>;  // VPS, then server
```
Order of `SaveForward`: validate → read the current state → check occupancy → apply on the VPS → apply on the server → write the rules file → commit the database. A failure on the server re-applies the previous set on the VPS.

- [ ] **Step 1:** Tests with a fake in-memory `Runner`:
  - automatic path: `Direct` if the machine is a peer of that VPS; otherwise `Host`; without `gateway` → error `network.no_gateway`;
  - port taken by a program, by another rule, by a third-party rule with a list or a range → `Conflict`, with who holds it in `detail`; tcp and udp do not conflict with each other;
  - two VPS with the same port through the server work if their WireGuard interfaces differ;
  - unresponsive VPS → `Unreachable` and the database untouched; failure on the server → VPS restored and database untouched; if the restore also fails, the rule is recorded as `Partial`;
  - a rule deleted from outside shows as `Missing` and comes back only with `Reapply`, never on its own;
  - after creation, a TCP port is tested from the public address: open → `Open`; not open → `Closed`, and the rule stays saved; UDP → `NotTestable`;
  - a target that is the server itself, the `gateway` or `127.0.0.0/8` is refused.
- [ ] **Step 2:** FAIL, implement, PASS.
- [ ] **Step 3:** Lab: `setup.sh` creates four networks with `ip netns` and `wg` (`internet`, `vps`, `host`, `guest`). `#[ignore]` tests, run in CI with `cargo test -p lab -- --ignored` in a `network` job with `sudo`, in both `iptables` modes: tcp and udp arrive through both paths; a removed rule stops working; an old rule with the same port and another destination gets no traffic; restarting from the saved file keeps everything; third-party rules stay identical.
- [ ] **Step 4:** Expected in CI: `network` passes. Commit: `feat(helper): manage port forwards`

### Task 6: Following the machine's address

**Files:** Create `crates/helper/src/net/follow.rs`, `crates/helper/tests/follow.rs`.

**Interfaces — Produces:**
```rust
pub struct Sighting { pub vmid: u32, pub mac: [u8; 6], pub ip: Ipv4Addr }
pub trait Sightings { async fn read(&self) -> Vec<Sighting>; }  // real: MAC from /etc/pve/{lxc,qemu-server}/*.conf × `ip neigh` and static address
pub enum Decision { Keep, Wait, Move(Ipv4Addr), Warn(FollowIssue) }
pub enum FollowIssue { OutsideLan, AddressTaken { vmid: Option<u32> }, NotSeen }
pub fn decide(current: Ipv4Addr, seen: &[Sighting], last: Option<Ipv4Addr>, lan: &Lan, vmid: u32) -> Decision;
```
It uses no ticket and does not change Proxmox. It runs every 30 s, only if there is a `Target::Guest` rule through the server.

- [ ] **Step 1:** Tests of `decide`: same address → `Keep`; new address once → `Wait`; twice → `Move`; outside the network, equal to the server's or the router's → `OutsideLan`; current address seen with another MAC → `AddressTaken`, without moving; stopped machine → `Keep`; two machines with the same address → `AddressTaken`.
- [ ] **Step 2:** Cycle test: `Move` re-applies only the server and records an audit line with the `system` user; a failure to apply keeps the old address and retries.
- [ ] **Step 3:** FAIL, implement, PASS. Commit: `feat(helper): keep forwards pointing at their guest`

### Task 7: VPS and WireGuard

**Files:** Create `crates/network/src/wg.rs`, `crates/helper/src/net/vps.rs`, `crates/network/tests/wg.rs`, `crates/helper/tests/vps.rs`. Modify `crates/helper/src/run.rs`, `crates/lab/tests/traffic.rs`.

**Interfaces — Produces:**
```rust
pub fn keypair() -> (Secret, WgKey);
pub fn free_address(used: &[Ipv4Net], server: Ipv4Net) -> Option<Ipv4Net>;
pub fn free_subnet(taken: &[Ipv4Net]) -> Option<Ipv4Net>;            // 10.N.0.0/24
pub fn parse_dump(text: &str) -> Vec<PeerSeen>;                      // { key, endpoint, allowed, handshake, rx, tx }
pub fn add_peer(conf: &str, peer: &PeerConf) -> String;              // keeps the rest of the file
pub fn remove_peer(conf: &str, key: &WgKey) -> String;
NetOp += AddVps { name, host, port, user, key: SecretText }, TrustHostKey { id, key }, DetectVps { id }, InstallWireguard { id },
         ConnectHost { id }, RemoveVps { id, forwards: Vec<i64> }, AddDevice { vps, name }, RemovePeer { vps, key }, RotateKeys { id }
NetReply += DeviceConfig { text: SecretText }   // AddDevice's one-time reply
```
`SecretText` serializes the value, but its `Debug` shows `***`.

- [ ] **Step 1:** Tests of `wg.rs`: a free address considers the peers **seen on the VPS**; the subnet does not overlap the server's routes; `remove_peer` and `add_peer` keep comments, `PostUp` and other peers; the derived public key matches a known pair.
- [ ] **Step 2:** Tests of `vps.rs`: the first connection returns the identity to confirm and nothing runs before that; `DetectVps` on an already configured VPS changes nothing; every write to `/etc/wireguard` first creates a `.pxh-<date>` copy; `RemoveVps` refuses unless `forwards` is exactly the active list; `AddDevice` does not store the device's private key.
- [ ] **Step 3:** Lab tests: install from scratch, connect the server, add a device and receive traffic; `RotateKeys` keeps the tunnel, and with the VPS refusing the new key it returns to the previous one within 30 s.
- [ ] **Step 4:** FAIL, implement, PASS. Commit: `feat(helper): manage VPS and WireGuard`

### Task 8: Tasks inside containers

**Files:** Create `packaging/proxhaven-guest-task@.service`, `packaging/guest-tasks/{wireguard,cloudflared}.sh`, `crates/helper/src/net/guests.rs`, `crates/helper/tests/guests.rs`, `packaging/test-guest-tasks.sh`. Modify `crates/web/Cargo.toml` (package files), `.github/workflows/package.yml`.

**Interfaces — Produces:**
```rust
pub enum GuestTask { InstallWireguard { vps: i64 }, RemoveWireguard, InstallCloudflared { tunnel: i64 }, RemoveCloudflared }
NetOp += RunGuestTask { vmid: u32, task: GuestTask }
pub struct TaskView { pub id: Uuid, pub vmid: u32, pub state: TaskState, pub log: Vec<String> }  // log without secrets
```
The helper writes the parameters to `/run/proxhaven-helper/tasks/<uuid>` (`0600`) and starts `proxhaven-guest-task@<uuid>`. The unit calls `pct exec <vmid> -- bash -s` with the packaged script; secrets go through stdin.

- [ ] **Step 1:** Tests with fake `systemctl` and `pct`: only running Debian or Ubuntu containers; a VM → `network.guest_unsupported`, with the option to create an external device; a `cloudflared` already installed with **another** tunnel requires confirmation; parameters deleted at the end, also on error; secrets absent from the log; one task per machine.
- [ ] **Step 2:** `packaging/test-guest-tasks.sh`: the scripts run twice in a row in a throwaway Debian container, with the same result; `bash -n` and `shellcheck` without warnings.
- [ ] **Step 3:** FAIL, implement, PASS. Commit: `feat(helper): install WireGuard and cloudflared in containers`

### Task 9: Cloudflare

**Files:** Create `crates/helper/src/net/cloudflare.rs`, `crates/helper/tests/cloudflare.rs`, `crates/cf-mock/` (simulated server, for tests only).

**Interfaces — Produces:**
```rust
pub struct Cloudflare { /* url, token */ }
impl Cloudflare { pub async fn verify(&self) -> Result<Vec<Grant>, CfError>;  // Grant::{Tunnels, Dns}
    pub async fn tunnels(&self) -> …; pub async fn ingress(&self, tunnel) -> Ingress; pub async fn put_ingress(&self, tunnel, &Ingress) -> …;
    pub async fn dns(&self, host: &Hostname) -> Option<Record>; /* create, replace and delete a record */ }
pub enum CfError { Denied(Grant), NotFound, Limited, Unreachable, Api(String) }
NetOp += AddAccount { name, account, token: SecretText }, RemoveAccount { id }, SaveRoute(RouteInput), RemoveRoute { tunnel, host },
         CreateTunnel { account, name, vmid }, AdoptTunnel { account, id, place: Place }, RemoveTunnel { id }
RouteInput { tunnel: i64, host: Hostname, service: Service, replace_dns: bool }   // Service: http|https|tcp|ssh|rdp + target + port
RouteView { .., origin: Panel | Outside, dns: Ok | Missing | Elsewhere { to: String }, shadowed: bool }
```
`Ingress` keeps the original JSON and changes only the requested entry; the last rule (`http_status:404`) stays at the end.

- [ ] **Step 1:** Tests with `cf-mock`: unknown entries and options are preserved; DNS pointing elsewhere → `Conflict`, changed only with `replace_dns`; DNS for another destination is not deleted; token without DNS → the route gets `dns: Missing`, and retrying does not duplicate; a three-part zone (`a.example.com.br`) is found; a repeated hostname → `shadowed`; 429 → `Limited`; the API refuses the token → it does not appear in the error.
- [ ] **Step 2:** Test: `RemoveTunnel` requires no routes and stops `cloudflared` first.
- [ ] **Step 3:** FAIL, implement, PASS. Commit: `feat(helper): manage Cloudflare tunnels`

### Task 10: Import and inspect

**Files:** Create `crates/legacy/src/secrets.rs`, `crates/helper/src/net/import.rs`, `crates/helper/tests/import.rs`. Modify `crates/legacy/src/{lib,reader,report}.rs`, `crates/legacy/tests/report.rs`.

**Interfaces — Produces:**
```rust
pub fn read_secrets(path: &Path) -> Result<LegacySecrets, LegacyError>;  // only the helper uses it; Debug as ***
pub struct Finding { pub id: String, pub kind: FindingKind, pub choices: Vec<Choice>, pub choice: Choice }
pub enum FindingKind { DisabledButActive, NotRegistered, DifferentTarget { registered, active }, HiddenOldRule, NeverConnectedPeer,
                       UnknownTunnel, TunnelWithoutGuest, RouteWithoutTunnel, UnknownTarget, SitesNotSupported { count: u32 } }
pub enum Choice { Import, Leave, RemoveLater }   // default: Leave
NetOp += Inspect, Decide { finding: String, choice: Choice }
```
`Issue` gains `HostRuleDifferentTarget` and `RouteWithoutTunnel`; `KnownGuest` gains `wg_ips`, from the peers and the rules' `vmid`.

- [ ] **Step 1:** Tests with the extended fictional database: a VPN destination tied to a VM through `vmid` is not "unknown"; the same port with another destination shows up; a route without a tunnel is explained; disabled leftovers, a hidden old rule and a peer that never connected show up, with `Leave`; registered sites require confirmation; importing twice does not duplicate; rule `ids` are preserved; the SSH key is read from the registered path, only inside WG Manager's folder and without following links.
- [ ] **Step 2:** Test: after importing, the generated chains match the `WGM-*` ones from the real anonymized output, changing only names and comments.
- [ ] **Step 3:** FAIL, implement, PASS. Commit: `feat(helper): import the WG Manager setup`

### Task 11: The switch and the way back

**Files:** Create `crates/helper/src/net/takeover.rs`, `crates/helper/tests/takeover.rs`. Modify `crates/helper/src/run.rs`, `crates/lab/tests/traffic.rs`.

**Interfaces — Produces:**
```rust
pub enum Stage { Idle, Inspected, BackedUp, Stopped, Trying { place: Place, until: SystemTime }, RolledBack { place: Place, why: String },
                 Done { until_undo: SystemTime }, Undone }
pub enum Place { Vps(i64), Host }
NetOp += BackUp, StopLegacy, Take { place: Place }, Keep { place: Place }, GiveBack { place: Place }, UndoTakeover, RemoveLeftovers { findings: Vec<String> }, CleanUp
Script += Arm { seconds }, Swap, Disarm, Restore, ArmCheck
```
`Arm` schedules on the machine itself, with `systemd-run --on-active`, a script that re-links `WGM-*` and unlinks `PXH-*`. `Swap` swaps the hooks in a single `iptables-restore --noflush` per table: `filter` first, then `nat`. The rules file is written only on `Keep`. The `WGM-*` chains are left without hooks.

- [ ] **Step 1:** Sequence tests with a fake `Runner`: no step can be skipped; `Take` refuses without a verified copy or with WG Manager active; a failed `ArmCheck` → nothing is swapped; `Arm` always before `Swap`; a connection lost after `Swap` → `Trying` and, once the deadline passes, the state read decides `RolledBack`; a helper restarted mid-way resumes from the real state; `Keep` after the deadline is refused.
- [ ] **Step 2:** Before and after comparison test: a service that already did not respond is not a failure; one that responded and stopped → automatic rollback; UDP → "check it yourself".
- [ ] **Step 3:** Lab tests, in both `iptables` modes: an open TCP connection survives the switch and the rollback; during 200 consecutive swaps, no packet reaches the destination of the hidden old rule; killing the helper after `Swap` → the rollback happens; rebooting before `Keep` → the old rules apply; `UndoTakeover` restores the hooks and re-enables the service.
- [ ] **Step 4:** Tests: `UndoTakeover` lists the changes made afterwards and refuses after 30 days; `RemoveLeftovers` accepts only lines marked `RemoveLater` and still identical; `CleanUp` only after the deadline.
- [ ] **Step 5:** FAIL, implement, PASS. Commit: `feat(helper): take over from WG Manager with automatic rollback`

### Task 12: Network API

**Files:** Create `crates/web/src/routes/network.rs`, `crates/web/tests/network.rs`. Modify `crates/web/src/{routes/mod,overview,error}.rs`, `crates/web/tests/{common/mod,logs}.rs`.

**Interfaces — Produces** (body and response use the `protocol` types; changes carry `If-Match: <revision>`):
```
GET  /api/network                      POST|PUT|DELETE /api/network/forwards[/{id}]     POST /api/network/reapply
POST /api/network/vps[/{id}/{trust|detect|install|connect|rotate}]   DELETE /api/network/vps/{id}
POST|DELETE /api/network/vps/{id}/peers      POST /api/network/guests/{vmid}/tasks      GET /api/network/tasks/{id}
POST|DELETE /api/network/cloudflare/{accounts|tunnels|routes}        POST /api/network/takeover/{step}
```
New codes: `network.stale` 409, `network.port_in_use` 409, `network.unreachable` 502, `network.host_key_changed` 409, `network.no_gateway` 409, `network.guest_unsupported` 422, `network.cloudflare_denied` 502, `network.dns_elsewhere` 409, `network.takeover_order` 409, `network.legacy_active` 409.
`Overview.external` comes from the helper after the switch and keeps coming from WG Manager before it. New alerts: `network.rule_missing`, `network.vps_silent`, `network.tunnel_down`, `network.address_taken`, `network.legacy_running` (WG Manager started again after the switch).

- [ ] **Step 1:** Tests: no session 401; no CSRF 403; limited user 403 on every route; `If-Match` missing or old → 409; each code above reaches the response; a new device's response with `Cache-Control: no-store`; no secret in responses or logs, with the `logs.rs` test's secrets extended; the overview uses the right source before and after the switch.
- [ ] **Step 2:** FAIL, implement, PASS. Commit: `feat(web): expose the network API`

### Task 13: Ports and VPS screens

**Files:** Create `frontend/src/pages/network/{Ports,PortForm,Vps,VpsDetail}.tsx`, `frontend/src/pages/network/network.test.tsx`. Modify `frontend/src/{App,Layout}.tsx`, `frontend/src/api/{client,types}.ts`, `frontend/src/i18n/*.json`, `frontend/src/test/data.ts`.

**Interfaces — Produces:** routes `/network/ports`, `/network/vps`, `/network/vps/:id`; `useNetwork(): { view, reload, change }`, where `change` sends the revision and, on `network.stale`, reloads and shows what changed.

- [ ] **Step 1:** Tests: **Network** appears only for administrators; the form suggests the machine, not the address; "No response" never uses the active color; a busy port shows by whom; UDP shows "cannot be tested from here"; a closed TCP port reminds you to open it at the provider; before the switch the area is read-only and leads to the switch screen; an error when saving keeps what was typed; removing asks for confirmation with port and machine; a changed identity explains the risk and does not offer "ignore"; the device configuration warns that it appears only once and disappears on leaving.
- [ ] **Step 2:** FAIL, implement with delivery 1's look, PASS; same keys in the three languages. Commit: `feat(ui): add ports and VPS screens`

### Task 14: Cloudflare and machine screens, and alerts

**Files:** Create `frontend/src/pages/network/Cloudflare.tsx`. Modify `frontend/src/pages/{Guest,Home,Machines}.tsx`, tests and languages.

- [ ] **Step 1:** Tests: a route "created outside the panel" has no delete button without an extra confirmation; DNS elsewhere shows where it points before replacing; a token shows what is missing; the machine page lists ports, tunnels and hostnames with actions for administrators only; each new alert leads to the right screen.
- [ ] **Step 2:** FAIL, implement, PASS. Commit: `feat(ui): add Cloudflare and guest network details`

### Task 15: The switch screen

**Files:** Create `frontend/src/pages/network/Takeover.tsx`, `frontend/src/pages/network/takeover.test.tsx`. Remove `frontend/src/pages/Migration.tsx` and its test; `/migration` redirects to `/network/takeover`.

- [ ] **Step 1:** Tests: one step at a time, always saying what changes; countdown with "Keep" and "Go back now"; reloading the page during the countdown keeps the right time; rolled back on its own → explains and allows trying again; "Back to WG Manager" lists the changes that stop applying and the deadline; leftover removal shows the exact lines; focus and screen readers announce the countdown only at 60, 30 and 10 s.
- [ ] **Step 2:** FAIL, implement, PASS. Commit: `feat(ui): guide the takeover`

### Task 16: Package and full scenarios

**Files:** Modify `packaging/proxhaven-helper.service`, `packaging/debian/{postinst,postrm}`, `packaging/test-package.sh`, `e2e/run.sh`, `Cargo.toml` (version `0.2.0`), `README.md`. Create `e2e/tests/network.spec.ts`, `e2e/tests/takeover.spec.ts`.

Helper unit: `StateDirectory=proxhaven-helper` (`0700`), `RuntimeDirectory=proxhaven proxhaven-helper`, `ReadWritePaths=/etc/wireguard /etc/iptables /etc/sysctl.d`, `After=netfilter-persistent.service`. It keeps `NoNewPrivileges`, `ProtectSystem=strict` and only `CAP_NET_ADMIN` and `CAP_NET_RAW`. New dependencies: `openssh-client`, `wireguard-tools`, `iptables-persistent`.

- [ ] **Step 1:** Package tests: upgrading from `0.1.0` (downloaded from delivery 1's artifact) keeps data; the `proxhaven` user cannot read the helper's database, key or folder; `remove` keeps rules and data; `purge` refuses to delete the key while `PXH-*` rules are active and says how to proceed.
- [ ] **Step 2:** Browser scenarios, in 3 languages, 1440 and 390 px, with accessibility: create, edit and remove a port; add a VPS; a Cloudflare route; a full switch, with automatic rollback and with "Back to WG Manager".
- [ ] **Step 3:** Full suite, `clippy`, `cargo audit`, `cargo deny` and CI. Expected: everything passes; memory at rest below 50 MB in the package test.
- [ ] **Step 4:** Commit: `feat: package the network features as 0.2.0`

### Task 17: Real validation

Each step that changes something on the server or the VPS asks for authorization at the time. Before each one, say what changes and how to go back.

- [ ] **Step 1:** Record the state of the server and both VPS: rules, tunnels, ports that answer and domains that answer.
- [ ] **Step 2:** Upgrade the package to `0.2.0`. Check that nothing in the network changed and that delivery 1 still works.
- [ ] **Step 3:** **Inspect**, read-only, and decide each difference with the user.
- [ ] **Step 4:** Backups; check that they open.
- [ ] **Step 5:** Rehearsal on the VPS without registered ports: take over, **let the automatic rollback happen**, take over again and keep.
- [ ] **Step 6:** On the other VPS and the server, at an agreed time: take over, test the TCP ports, the user checks the UDP ones, and keep.
- [ ] **Step 7:** Test "Back to WG Manager" and redo the switch.
- [ ] **Step 8:** Create and remove a test port. A test route on Cloudflare, if the user authorizes it.
- [ ] **Step 9:** With authorization, reboot the server and check that everything comes back. Measure memory.
- [ ] **Step 10:** Record in `docs/validation-delivery-2.md`, without addresses, domains or names. Commit: `docs: record the delivery 2 validation`

## Design coverage

| Design section | Tasks |
|---|---|
| 4. Architecture | 2, 4, 8, 16 |
| 5. Secrets | 3, 4, 12 |
| 6. Ports | 1, 5, 6, 13 |
| 7. VPS and WireGuard | 7, 8, 13 |
| 8. Cloudflare | 9, 14 |
| 9. Sites (warning only) | 10 |
| 10. The switch | 10, 11, 15 |
| 11. Screens | 13, 14, 15 |
| 12. Failures | 3, 4, 5, 11 |
| 13. Tests | 5, 11, 16 |
| 14. Done when | 16, 17 |
