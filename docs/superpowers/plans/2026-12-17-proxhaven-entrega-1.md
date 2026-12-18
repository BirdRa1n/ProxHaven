# ProxHaven, entrega 1: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Um painel em Rust, instalável ao lado do oficial, para ver e operar as máquinas existentes do Proxmox em três idiomas e simular a migração do WG Manager.

**Architecture:** `proxhaven-web` (sem privilégios) serve a interface e conversa com a API do Proxmox usando o ticket de cada usuário. `proxhaven-helper` (root) atende por socket Unix a três operações de leitura. O Proxmox é a única fonte da verdade.

**Tech Stack:** Rust 1.100, Tokio, Axum, reqwest + rustls, rusqlite (SQLite embutido), React 18, TypeScript, Vite, react-i18next, xterm.js, noVNC, Vitest, Playwright, cargo-deb.

**Spec:** [2026-12-17-proxhaven-entrega-1-design.md](../specs/2026-12-17-proxhaven-entrega-1-design.md)

**Protótipo visual:** https://claude.ai/artifact/XmGC5oeXbMnyaggiXZUFjS (página "Versão escolhida")

## Global Constraints

- Branch `proxhaven`, criada a partir de `origin/feature/v2-redesign`. Nada vai para a `main` sem pedido explícito.
- Alvo: Debian 13 / Proxmox VE 9, amd64. O servidor não precisa de Rust, Node nem Python.
- `unsafe_code = "forbid"` em todo o workspace. Clippy sem avisos.
- Porta padrão 8787. Configuração em `/etc/proxhaven`, dados em `/var/lib/proxhaven`, socket em `/run/proxhaven/helper.sock`.
- Nenhuma opção para ignorar a verificação do certificado do Proxmox.
- Senhas, tickets, tokens e chaves nunca aparecem em log, erro ou resposta, exceto a senha temporária do console da VM. Tipos que os guardam implementam `Debug` com `***`.
- Sessão: 8 horas no máximo, 1 hora sem atividade. Login: 8 falhas em 10 minutos, por endereço e por conta.
- Idiomas `pt-BR`, `en` e `es` com as mesmas chaves. Padrão: idioma do navegador; se não for um deles, `en`.
- Erros da API: `{"code": "<código>", "detail": "<texto técnico opcional>"}`. A interface traduz o código.
- Cores das métricas: processador `#8B75F0`, memória `#0FA392`, disco `#C9822B`, rede `#3E86E8`. Destaque `#B9A8FF`. Fundo `#050509`, cartão `#0C0C14`.
- Nenhum teste automático acessa o servidor real. Dados de teste usam nomes e IPs fictícios (`192.0.2.0/24`).

## Review Focus

1. **Ticket do Proxmox vence com a aba aberta** (duração de 2 horas): deve ser renovado sem o usuário perceber; se a renovação falhar, volta ao login e depois à mesma tela. Tarefas 7 e 11.
2. **VM sem dados de disco** (a API informa uso 0 para VMs): mostrar "–", nunca "0%", e não gerar aviso. Storage com total 0 não pode dividir por zero. Tarefa 8.
3. **Máquina removida no painel oficial enquanto está aberta aqui**: dizer que ela não existe mais e oferecer a volta à lista. Tarefas 8 e 12.
4. **Proxmox reinicia no meio do uso**: manter os últimos dados com o horário, tentar de novo e se recuperar sozinho. Tarefas 9 e 12.
5. **Clique duplo em "Desligar"**: gerar uma única tarefa, e a segunda tentativa receber `task.busy`. Tarefa 8.

## Estrutura de arquivos

```
Cargo.toml  rust-toolchain.toml  deny.toml  .github/workflows/ci.yml
crates/
  pve-client/src/  lib.rs  tls.rs  auth.rs  guests.rs  metrics.rs  tasks.rs  console.rs  error.rs
  pve-mock/src/    lib.rs  main.rs           servidor simulado, só para testes
  protocol/src/    lib.rs                    mensagens e codificação do socket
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

### Task 1: Base do workspace

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `deny.toml`, `.github/workflows/ci.yml`, `crates/*/Cargo.toml` com `lib.rs`/`main.rs` vazios
- Delete: `backend/`, `frontend/`, `install.sh`, `requirements.txt`, `.env.example`, `version.json` (continuam em `feature/v2-redesign`)
- Modify: `.gitignore` (acrescentar `target/`), `README.md`

**Interfaces:**
- Produces: workspace com lints herdados, usado por todos os crates.

- [ ] **Step 1:** Criar a branch: `git switch -c proxhaven origin/feature/v2-redesign`. Levar junto `docs/superpowers/`.
- [ ] **Step 2:** Remover o código antigo e criar o workspace com `[workspace.lints.rust] unsafe_code = "forbid"` e `[workspace.lints.clippy] all = "deny"`. `Cargo.lock` é versionado.
- [ ] **Step 3:** Criar a CI com três trabalhos, em contêiner `debian:trixie`: `cargo fmt --check`, `cargo clippy --all-targets`, `cargo test`; `cargo audit` e `cargo deny check`; testes do frontend (ativado na tarefa 11).
- [ ] **Step 4:** Reescrever o `README.md`: o que é o ProxHaven, estado "em desenvolvimento", link para o design, instruções do WG Manager apontando para a branch antiga e a frase "Projeto independente, sem afiliação com a Proxmox Server Solutions GmbH."
- [ ] **Step 5:** Run: `cargo clippy --all-targets && cargo test`. Expected: compila sem avisos.
- [ ] **Step 6:** Commit: `chore: inicia o workspace do ProxHaven`

---

### Task 2: Cliente do Proxmox, conexão e login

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
pub struct Ticket { pub userid: String, /* ticket e csrf privados */ pub issued_at: Instant }
impl Permissions { pub fn has(&self, path: &str, privilege: &str) -> bool } // considera propagação do caminho pai
pub enum PveError { Unauthorized, Forbidden, NotFound, Unreachable, CertificateMismatch, Api { status: u16, message: String } }
```
- `pve_mock::MockPve::start() -> MockPve` com `url()`, `leaf_der()`, `calls()` e métodos para mudar estado. Contas: `admin@pve`, `viewer@pve` (só `VM.Audit` em `/vms/201`) e `totp@pve` (código `123456`).

- [ ] **Step 1:** Escrever os testes, todos contra o `MockPve`:
  - `login_returns_ticket`: `admin@pve` resulta em `Login::Done` com `userid == "admin@pve"`.
  - `wrong_password_is_unauthorized`.
  - `totp_flow`: `NeedsTfa`, depois `login_totp(.., "123456")` funciona e `"000000"` dá `Unauthorized`.
  - `rejects_other_certificate`: cliente criado com outro certificado recebe `CertificateMismatch` e `calls()` está vazio.
  - `debug_hides_secrets`: `format!("{ticket:?}")` contém `***` e não contém o ticket.
  - `viewer_permissions`: `has("/vms/201","VM.Audit")` verdadeiro e `has("/","Sys.Modify")` falso.
- [ ] **Step 2:** Run: `cargo test -p pve-client`. Expected: FAIL, itens não definidos.
- [ ] **Step 3:** Implementar. O TLS usa um verificador rustls que exige que o certificado apresentado seja **idêntico** ao fixado e delega a conferência das assinaturas ao provedor criptográfico. Isso atende tanto ao certificado padrão quanto a um personalizado. Tempo limite de 10 s. O segundo fator usa `tfa-challenge` em `POST /access/ticket`, com senha `totp:<código>`.
- [ ] **Step 4:** Run: `cargo test -p pve-client`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(pve): conexão verificada e login com segundo fator`

---

### Task 3: Cliente do Proxmox, máquinas, métricas e tarefas

**Files:**
- Create: `crates/pve-client/src/{guests,metrics,tasks,console}.rs`
- Test: `crates/pve-client/tests/guests.rs`

**Interfaces:**
- Consumes: `PveClient`, `Ticket`, `PveError`.
- Produces (todos os métodos recebem `&Ticket`):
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
async fn guest_history / node_history(..) -> Result<Vec<Sample>, PveError>   // últimas 24 h
async fn power(.., &GuestRef, PowerAction) -> Result<Upid, PveError>
async fn task_status(.., &Upid) -> Result<TaskStatus, PveError>
async fn open_console(.., &GuestRef) -> Result<ConsoleTicket, PveError>      // termproxy (LXC) ou vncproxy (VM)
async fn console_socket(.., &GuestRef, &ConsoleTicket) -> Result<WsStream, PveError>
```

- [ ] **Step 1:** Escrever os testes:
  - `resources_are_typed`: o simulado devolve 1 nó, 3 máquinas e 2 storages com os valores esperados.
  - `qemu_disk_usage_is_unknown`: VM com `disk: 0` resulta em `disk == None`; container com uso resulta em `Some`.
  - `viewer_sees_only_allowed`: `viewer@pve` recebe só a máquina 201.
  - `history_keeps_gaps`: amostra sem `cpu` vira `None`, não zero.
  - `stopped_guest_has_no_ip`: `ip == None`, sem erro.
  - `vm_without_agent_has_no_ip`: erro do agente convidado também resulta em `None`.
  - `shutdown_sends_csrf`: o simulado recusa `POST` sem o cabeçalho `CSRFPreventionToken`.
- [ ] **Step 2:** Run: `cargo test -p pve-client`. Expected: FAIL nos novos testes.
- [ ] **Step 3:** Implementar. `resources` usa uma chamada a `/cluster/resources`, e a versão vem de `/version`. IP de container vem de `/interfaces`; de VM, do agente convidado.
- [ ] **Step 4:** Run: `cargo test -p pve-client`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(pve): máquinas, métricas, tarefas e console`

---

### Task 4: Protocolo e serviço root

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
- Quadro: tamanho em `u32` big-endian seguido de JSON. Pedido até 64 KiB, resposta até 8 MiB.
- `LegacyData` nasce vazia aqui e é preenchida na tarefa 6.

- [ ] **Step 1:** Escrever os testes:
  - `status_works`.
  - `rejects_other_uid`: servidor configurado com outro uid fecha a conexão sem responder.
  - `rejects_unknown_operation`: `{"op":"Exec"}` resulta em `BadRequest`.
  - `rejects_oversized_frame`: tamanho declarado de 1 GiB encerra a conexão sem alocar.
  - `legacy_requires_admin`: ticket de `viewer@pve` e ticket inválido resultam em `Forbidden`.
  - `slow_client_times_out`: cliente que não termina o quadro é desconectado em 5 s.
- [ ] **Step 2:** Run: `cargo test -p helper`. Expected: FAIL.
- [ ] **Step 3:** Implementar. O uid vem de `UnixStream::peer_cred()`. O certificado vem de `/etc/pve/local/pveproxy-ssl.pem` se existir; senão, de `/etc/pve/local/pve-ssl.pem`. `LegacySnapshot` confirma `Sys.Modify` em `/` com o ticket recebido **antes** de qualquer leitura.
- [ ] **Step 4:** Run: `cargo test -p helper`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(helper): serviço root com operações fechadas`

---

### Task 5: Leitura e relatório do WG Manager

**Files:**
- Create: `crates/legacy/src/{lib,reader,nat,report}.rs`, `crates/legacy/tests/fixtures/schema_v2.sql`
- Test: `crates/legacy/tests/report.rs`

**Interfaces:**
- Produces:
```rust
pub fn snapshot(source: &Path, dest: &Path) -> Result<(), LegacyError>;   // backup do SQLite, origem só para leitura
pub fn read(db: &Path) -> Result<LegacyData, LegacyError>;                // UnsupportedSchema se faltar tabela ou coluna
pub fn parse_nat(iptables_save: &str) -> Vec<HostRule>;                   // só DNAT; `managed` = cadeia WGM-PRE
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
- Segredos viram `bool` ("presente") já na leitura e não existem em `LegacyData`.

- [ ] **Step 1:** Criar `schema_v2.sql` a partir de `backend/database.py` da branch `feature/v2-redesign`, com todas as tabelas.
- [ ] **Step 2:** Escrever os testes:
  - `counts_match`: base com 2 VPS, 17 regras, 6 containers, 5 túneis, 8 rotas e 1 credencial devolve esses totais.
  - um teste para cada variante de `Issue`, com exatamente um item esperado.
  - `both_protocol_matches_tcp_and_udp`: regra `both` desativada e ativa no host em TCP e UDP gera 2 itens.
  - `source_is_untouched`: hash do arquivo original igual antes e depois, com o banco aberto por outro processo.
  - `unknown_schema_is_refused`: banco sem `port_rules.mode` resulta em `UnsupportedSchema`.
  - `secrets_never_leave`: valor sentinela nos campos secretos não aparece no JSON de `LegacyData`.
- [ ] **Step 3:** Run: `cargo test -p legacy`. Expected: FAIL.
- [ ] **Step 4:** Implementar as quatro funções.
- [ ] **Step 5:** Run: `cargo test -p legacy`. Expected: PASS.
- [ ] **Step 6:** Commit: `feat(legacy): leitura do WG Manager e relatório de migração`

---

### Task 6: Ligar a leitura ao serviço root

**Files:**
- Modify: `crates/helper/src/ops.rs`, `crates/protocol/src/lib.rs`
- Test: `crates/helper/tests/legacy.rs`

**Interfaces:**
- Consumes: `legacy::{snapshot, read, parse_nat}`.
- Produces: `Response::Legacy(LegacyData)` completo.

- [ ] **Step 1:** Escrever os testes:
  - `returns_data_and_host_rules`: com banco de exemplo e `iptables-save` simulado, devolve os dois.
  - `missing_install_is_not_an_error`: sem o banco, responde `NotInstalled`.
  - `snapshot_is_removed`: a pasta temporária fica vazia após sucesso e após falha.
- [ ] **Step 2:** Run: `cargo test -p helper`. Expected: FAIL.
- [ ] **Step 3:** Implementar. O caminho do banco vem só da configuração do helper (padrão `/opt/wg-proxy-manager/data.db`), nunca do pedido. O comando é `/usr/sbin/iptables-save -t nat`, sem shell.
- [ ] **Step 4:** Run: `cargo test -p helper`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(helper): leitura dos dados do WG Manager`

---

### Task 7: Servidor web, sessão e proteções

**Files:**
- Create: `crates/web/src/{main,config,state,session,error,security,db,assets}.rs`, `crates/web/src/routes/auth.rs`
- Test: `crates/web/tests/{auth,security}.rs`

**Interfaces:**
- Consumes: `PveClient`, `HelperClient`.
- Produces:
```rust
pub struct Config { pub listen: SocketAddr, pub origin: Option<Url>, pub tls_cert: PathBuf, pub tls_key: PathBuf,
    pub pve_url: Url, pub helper_socket: PathBuf, pub data_dir: PathBuf }      // TOML em /etc/proxhaven/config.toml
pub struct CurrentUser { pub userid: String, pub ticket: Ticket, pub session: SessionId } // extrator do Axum
pub struct ApiError { pub status: StatusCode, pub code: &'static str, pub detail: Option<String> }
```
- Rotas: `GET /api/auth/realms`, `POST /api/auth/login`, `POST /api/auth/totp`, `POST /api/auth/logout`, `GET /api/auth/me` → `{userid, csrf, language, capabilities}`.
- Códigos: `auth.invalid`, `auth.totp_invalid`, `auth.rate_limited`, `auth.expired`, `csrf.invalid`, `pve.unreachable`, `pve.forbidden`, `pve.certificate`, `pve.error`, `guest.not_found`, `task.busy`, `internal`.

- [ ] **Step 1:** Escrever os testes:
  - `cookie_flags`: cookie `__Host-proxhaven` com `HttpOnly`, `Secure`, `SameSite=Strict` e `Path=/`.
  - `session_id_changes_after_login` e `logout_invalidates_session`.
  - `ninth_failure_is_limited`: a nona tentativa em 10 minutos recebe 429 e `auth.rate_limited`, tanto pelo mesmo endereço quanto pela mesma conta em endereços diferentes.
  - `post_without_csrf_is_403`.
  - `idle_session_expires` em 1 h e `absolute_limit` em 8 h, com relógio simulado. Requisições automáticas (`/api/live`) não contam como atividade.
  - `ticket_is_renewed`: após 1 h de uso, o ticket é renovado uma única vez, mesmo com 10 requisições simultâneas.
  - `renew_failure_ends_session`: resposta 401 com `auth.expired`.
  - `security_headers`: CSP `default-src 'self'` com `frame-ancestors 'none'`, `nosniff` e `no-referrer`.
  - `unknown_api_route_is_json_404`.
  - `logs_have_no_password`: senha sentinela não aparece na saída de log.
- [ ] **Step 2:** Run: `cargo test -p web`. Expected: FAIL.
- [ ] **Step 3:** Implementar. Sessões ficam só em memória, com 256 bits aleatórios. Ao iniciar, o certificado do Proxmox é pedido ao helper; em `CertificateMismatch`, é pedido de novo uma vez. Sem arquivos TLS, gerar certificado próprio em `data_dir`, com a chave em modo 600.
- [ ] **Step 4:** Run: `cargo test -p web`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(web): login, sessão e proteções`

---

### Task 8: API do painel, máquinas e ações

**Files:**
- Create: `crates/web/src/routes/{overview,guests,tasks,migration,prefs}.rs`
- Modify: `crates/web/src/db.rs`
- Test: `crates/web/tests/{overview,guests,migration}.rs`

**Interfaces:**
- Consumes: métodos da tarefa 3, `legacy::report`, `CurrentUser`.
- Produces:
  - `GET /api/overview` → `{nodes, guests, storages, alerts, external | null, at}`
  - `GET /api/guests/{node}/{kind}/{vmid}` → `{guest, detail, storages, can: {power, console}}`
  - `GET /api/nodes/{node}/history` e `GET /api/guests/{node}/{kind}/{vmid}/history` → até 288 amostras
  - `POST /api/guests/{node}/{kind}/{vmid}/power` `{action}` → `{task}`
  - `GET /api/tasks/{id}` → `TaskStatus`
  - `GET /api/migration` → `MigrationReport`
  - `PUT /api/prefs` `{language}`
- Avisos: `{code, subject, value}`, com códigos `guest.disk_high`, `storage.high`, `guest.should_run` e `migration.issues`.
- Tabelas: `prefs(userid PRIMARY KEY, language)` e `audit(id, at, userid, ip, action, target, result)`.

- [ ] **Step 1:** Escrever os testes:
  - `disk_alert_starts_at_80`: 80% gera aviso e 79,9% não.
  - `unknown_disk_has_no_alert` e `empty_storage_does_not_panic` (total 0).
  - `should_run_alert`: `onboot` e desligada gera aviso; modelos (templates) são ignorados.
  - `viewer_gets_no_external_access`: `external` é `null` e `/api/migration` responde 403.
  - `viewer_cannot_power`: 403 `pve.forbidden`, e a tentativa fica na auditoria.
  - `double_shutdown_runs_once`: dois pedidos simultâneos geram uma tarefa e um `task.busy`.
  - `removed_guest_is_404`: `guest.not_found`.
  - `invalid_language_is_rejected`: `fr` resulta em 422.
  - `audit_records_result`: usuário, alvo e resultado gravados após a tarefa terminar, mesmo com o navegador fechado.
- [ ] **Step 2:** Run: `cargo test -p web`. Expected: FAIL.
- [ ] **Step 3:** Implementar. O vínculo entre máquina e acesso externo usa `vmid` e, na falta dele, o IP de destino. O helper é consultado no máximo a cada 60 s por usuário.
- [ ] **Step 4:** Run: `cargo test -p web`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(web): painel, máquinas, ações e simulação da migração`

---

### Task 9: Dados ao vivo

**Files:**
- Create: `crates/web/src/live.rs`
- Test: `crates/web/tests/live.rs`

**Interfaces:**
- Produces: `GET /api/live` (SSE) com eventos `overview` (mesmo formato de `/api/overview`), `stale` `{since}` e `expired`.

- [ ] **Step 1:** Escrever os testes, com relógio simulado:
  - `polls_every_5s_only_with_listeners`: sem ouvintes, nenhuma chamada ao simulado.
  - `two_tabs_share_one_poll`: mesma sessão com duas abas gera uma consulta por ciclo.
  - `users_never_share_data`: `viewer@pve` nunca recebe máquina que não seja a 201, com `admin@pve` conectado ao mesmo tempo.
  - `recovers_after_outage`: simulado fora do ar gera `stale` uma vez, novas tentativas em 5, 10, 20 e no máximo 60 s, e `overview` quando volta.
  - `logout_closes_stream`.
- [ ] **Step 2:** Run: `cargo test -p web --test live`. Expected: FAIL.
- [ ] **Step 3:** Implementar uma tarefa por sessão, com canal `watch`, encerrada quando o último ouvinte sai.
- [ ] **Step 4:** Run: `cargo test -p web --test live`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(web): atualização ao vivo`

---

### Task 10: Console

**Files:**
- Create: `crates/web/src/routes/console.rs`
- Test: `crates/web/tests/console.rs`

**Interfaces:**
- Consumes: `open_console`, `console_socket`.
- Produces: `POST /api/guests/{node}/{kind}/{vmid}/console` → `{id, type: "term" | "vnc", password?}`; `GET /api/console/{id}` (WebSocket).

- [ ] **Step 1:** Escrever os testes:
  - `rejects_foreign_origin`: 403.
  - `id_is_single_use_and_expires`: segundo uso e uso após 30 s são recusados.
  - `id_belongs_to_session`: outra sessão recebe 403.
  - `term_roundtrip`: texto enviado volta pelo simulado, nos dois sentidos.
  - `logout_closes_console`.
  - `typing_counts_as_activity`: a sessão não vence enquanto há digitação.
- [ ] **Step 2:** Run: `cargo test -p web --test console`. Expected: FAIL.
- [ ] **Step 3:** Implementar. Para containers, o servidor faz a autenticação do termproxy (`usuário:ticket\n`, espera `OK`) e o navegador nunca vê o ticket. Para VMs, usar `websocket=1` e `generate-password=1` e devolver só a senha temporária.
- [ ] **Step 4:** Run: `cargo test -p web --test console`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(web): console de containers e VMs`

---

### Task 11: Interface, base, idiomas e login

**Files:**
- Create: `frontend/` (Vite + React + TypeScript), `src/api/client.ts`, `src/i18n/{index.ts,pt-BR.json,en.json,es.json}`, `src/i18n/format.ts`, `src/ui/`, `src/Layout.tsx`, `src/pages/Login.tsx`
- Modify: `.github/workflows/ci.yml`
- Test: `frontend/src/**/*.test.ts(x)`

**Interfaces:**
- Produces: `api.<rota>()` tipada, que lança `ApiError {code, detail}`; `useT()`; `fmt.bytes(n)`, `fmt.percent(n | null)`, `fmt.duration(s)`, `fmt.time(ts)`; `<Card>`, `<Ring>`, `<Button>`, `<Badge>`, `<Confirm>`.

- [ ] **Step 1:** Escrever os testes (Vitest):
  - `same_keys_in_all_languages`: conjuntos de chaves idênticos, incluindo plurais, e nenhum valor vazio.
  - `every_error_code_is_translated`: todos os códigos da tarefa 7 existem nos três.
  - `detects_language`: `pt-PT` → `pt-BR`, `es-MX` → `es`, `fr` → `en`.
  - `formats_by_language`: 15,4% em `pt-BR` e `es`, 15.4% em `en`; `fmt.percent(null)` → `–`.
  - `expired_session_returns_to_page`: após `auth.expired` e novo login, volta para a rota anterior.
  - `login_asks_totp_only_when_needed`.
- [ ] **Step 2:** Run: `npm test --prefix frontend`. Expected: FAIL.
- [ ] **Step 3:** Implementar conforme o protótipo. Fonte Inter embutida. Uma regra de lint proíbe texto solto em JSX. Só aparecem no menu: Painel, Máquinas e Migração.
- [ ] **Step 4:** Run: `npm test --prefix frontend && npm run build --prefix frontend`. Expected: PASS e `dist/` gerado.
- [ ] **Step 5:** Commit: `feat(ui): base da interface, idiomas e login`

---

### Task 12: Painel inicial e tela da máquina

**Files:**
- Create: `frontend/src/pages/{Home,Guest}.tsx`, `frontend/src/charts/{Area,Bars,Spark}.tsx`, `frontend/src/api/live.ts`
- Test: `frontend/src/pages/*.test.tsx`, `frontend/src/charts/*.test.tsx`

**Interfaces:**
- Consumes: `/api/overview`, `/api/live`, históricos e componentes da tarefa 11.
- Produces: `useOverview()` → `{data, staleSince}`; `<Area points color format label />`, com `points: {t: number, v: number | null}[]`.

- [ ] **Step 1:** Escrever os testes:
  - `gap_breaks_the_line`: ponto `null` interrompe o traço.
  - `hover_and_keyboard_show_value`: mouse e setas mostram valor e horário.
  - `stale_banner`: com `staleSince`, mostra os últimos dados e o horário.
  - `removed_guest_message`: mensagem e botão de volta.
  - `hides_external_card` quando `external` é `null`.
  - `html_in_name_is_text`: máquina chamada `<img src=x>` aparece como texto.
  - `chart_has_table_view`: os mesmos valores disponíveis em tabela para leitor de tela.
- [ ] **Step 2:** Run: `npm test --prefix frontend`. Expected: FAIL.
- [ ] **Step 3:** Implementar as duas telas. Os gráficos são SVG próprios. Processador e rede começam em zero; memória usa linha sem preenchimento com a escala indicada.
- [ ] **Step 4:** Run: `npm test --prefix frontend`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(ui): painel inicial e tela da máquina`

---

### Task 13: Ações, console e migração na interface

**Files:**
- Create: `frontend/src/pages/{Console,Migration}.tsx`
- Modify: `frontend/src/pages/Guest.tsx`
- Test: `frontend/src/pages/{actions,migration}.test.tsx`

**Interfaces:**
- Consumes: rotas das tarefas 8 e 10.

- [ ] **Step 1:** Escrever os testes:
  - `confirm_names_the_guest`: desligar, reiniciar e forçar parada citam o nome; ligar não pede confirmação.
  - `force_stop_warns`: o texto avisa sobre possível perda de dados.
  - `buttons_follow_permissions`: sem `can.power`, os botões não aparecem.
  - `task_failure_shows_detail`: código traduzido e mensagem original do Proxmox nos detalhes.
  - `migration_lists_every_issue`: as seis variantes de `Issue` têm texto nos três idiomas.
- [ ] **Step 2:** Run: `npm test --prefix frontend`. Expected: FAIL.
- [ ] **Step 3:** Implementar. xterm.js para containers e noVNC para VMs, carregados só ao abrir o console. Conexão perdida oferece "Reconectar".
- [ ] **Step 4:** Run: `npm test --prefix frontend`. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(ui): ações, console e simulação da migração`

---

### Task 14: Testes de ponta a ponta

**Files:**
- Create: `e2e/playwright.config.ts`, `e2e/tests/{login,guests,console,a11y}.spec.ts`, `e2e/run.sh`
- Modify: `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: binários `pve-mock`, `proxhaven-helper` e `proxhaven-web`.

- [ ] **Step 1:** Escrever os cenários, executados em `pt-BR`, `en` e `es`, em 1440 e 390 px de largura:
  - login com e sem segundo fator;
  - desligar e ligar uma máquina, com o estado mudando na tela;
  - digitar no console e ver a resposta;
  - usar a tela da máquina só com o teclado;
  - nenhuma violação séria no axe e nenhuma rolagem horizontal da página.
- [ ] **Step 2:** Criar `run.sh`, que inicia os três processos em portas livres com dados temporários e os encerra ao final.
- [ ] **Step 3:** Run: `e2e/run.sh`. Expected: todos passam.
- [ ] **Step 4:** Commit: `test: fluxos completos nos três idiomas`

---

### Task 15: Pacote e instalação

**Files:**
- Create: `packaging/*`, `.github/workflows/release.yml`
- Modify: `crates/web/Cargo.toml` (seção `package.metadata.deb`), `README.md`

**Interfaces:**
- Produces: `proxhaven_<versão>_amd64.deb` e `SHA256SUMS`, anexados à release quando há tag `v*`; comando `proxhaven-setup`.

- [ ] **Step 1:** Criar as unidades do systemd. Ambas com `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp`, `RestrictAddressFamilies` e `SystemCallFilter=@system-service`. A web roda como `proxhaven`, sem nenhuma capability. O helper tem `ReadOnlyPaths=/etc/pve /opt/wg-proxy-manager` e só as capabilities que a leitura do NAT exigir, confirmadas em teste.
- [ ] **Step 2:** Criar `proxhaven-setup`: lista os endereços do servidor, sugere o do Tailscale se houver, exige confirmação para escutar em todas as interfaces, grava `config.toml` e inicia os serviços. O pacote **não** inicia a web antes disso.
- [ ] **Step 3:** Criar `postinst` e `prerm`: usuário de sistema, backup do banco antes de atualizar e remoção que preserva `/var/lib/proxhaven` (só `purge` apaga).
- [ ] **Step 4:** Na CI, em `debian:trixie`: gerar o pacote, instalar, conferir `systemd-analyze verify`, reinstalar por cima preservando os dados e remover. Run: trabalho `package`. Expected: PASS.
- [ ] **Step 5:** Commit: `build: pacote Debian e instalador`

---

### Task 16: Validação no servidor real

Cada passo que muda algo no servidor exige autorização do usuário no momento.

- [ ] **Step 1:** Pedir autorização para instalar o pacote. Antes, anotar o estado: serviços ativos, regras de NAT e hash do banco do WG Manager.
- [ ] **Step 2:** Instalar e rodar `proxhaven-setup` no endereço que o usuário escolher.
- [ ] **Step 3:** O usuário entra com a própria conta. Conferir os dados com o painel oficial.
- [ ] **Step 4:** Abrir a simulação da migração e comparar com a seção 8 do design.
- [ ] **Step 5:** Pedir ao usuário uma máquina de teste. Desligar, ligar e abrir o console. Testar também o console da VM, se ele autorizar ligá-la.
- [ ] **Step 6:** Criar com o usuário uma conta limitada, ou usar a que ele indicar, e conferir que vê o mesmo que no painel oficial.
- [ ] **Step 7:** Medir a memória em repouso: `systemctl show -p MemoryCurrent proxhaven-web proxhaven-helper`. Meta: soma abaixo de 50 MB.
- [ ] **Step 8:** Repetir as anotações do passo 1. Expected: NAT e hash inalterados, painel oficial e WG Manager ativos.
- [ ] **Step 9:** Registrar os resultados em `docs/validacao-entrega-1.md`, sem IPs nem nomes de domínio. Commit: `docs: validação da entrega 1`

## Cobertura do design

| Seção do design | Tarefas |
|---|---|
| 2. Objetivos | 8, 10, 12, 13 |
| 4. Arquitetura | 1, 4, 7 |
| 5. Segurança | 2, 4, 7, 8, 10, 15 |
| 6. Interface e idiomas | 11, 12, 13, 14 |
| 7. Dados ao vivo | 9, 12 |
| 8. Simulação da migração | 5, 6, 8, 13 |
| 9. Instalação | 15 |
| 10 e 11. Testes e critérios | 14, 16 |
