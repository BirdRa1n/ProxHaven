# ProxHaven, entrega 2: plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Gerenciar VPS, WireGuard, portas e Cloudflare pelo ProxHaven e assumir, com volta garantida, o que hoje é do WG Manager.

**Architecture:** O helper (root) passa a ser o dono da rede: guarda cadastro e segredos em um banco próprio e executa uma lista fechada de operações no servidor, nas VPS (por `ssh`) e na API do Cloudflare. A geração e a leitura de regras ficam em um crate puro, `network`. A parte web só repassa pedidos, com o ticket do usuário, e mostra o resultado.

**Tech Stack:** o da entrega 1, mais `aes-gcm`, `x25519-dalek` e `base64`; `ssh`, `iptables`, `wg` e `systemd-run` do sistema; `ip netns` nos testes com tráfego real.

**Spec:** [2026-12-17-proxhaven-entrega-2-design.md](../specs/2026-12-17-proxhaven-entrega-2-design.md)

## Global Constraints

- Branch `proxhaven`. Nada vai para a `main` sem pedido explícito. Commits em inglês, sem coautoria.
- Valem as restrições da entrega 1: `unsafe_code = "forbid"`, Clippy sem avisos, erros `{"code", "detail"}`, idiomas `pt-BR`, `en` e `es` com as mesmas chaves, dados de teste fictícios (`192.0.2.0/24`, `198.51.100.0/24`, `203.0.113.0/24`).
- Nenhum teste automático acessa o servidor real, as VPS ou o Cloudflare. Cada ação real pede autorização no momento.
- Cadeias: `PXH-PRE`, `PXH-POST` (nat) e `PXH-FWD` (filter). Comentário de cada regra: `pxh:<id>`. Regras de terceiros nunca são alteradas, exceto na remoção de sobras confirmada.
- Nenhum pedido do socket leva comando, caminho ou trecho de script. Textos do usuário passam pelos tipos validados da tarefa 1.
- Toda operação de rede, inclusive leitura, exige `Sys.Modify` em `/`, conferido pelo helper no Proxmox.
- **Um dono por vez:** enquanto o WG Manager estiver instalado e não houver troca concluída, a área de rede é só leitura, exceto as etapas da troca. O mesmo vale depois de "Voltar ao WG Manager". Código `network.legacy_active`.
- Segredos: AES-256-GCM, chave em `/etc/proxhaven/helper.key` (`root:root 0600`), banco em `/var/lib/proxhaven-helper/network.db` (pasta `0700`). Nunca em log, erro, resposta ou argumento de processo. Única exceção: a configuração de um participante novo, exibida uma vez.
- Prazos: volta automática 120 s; "Voltar ao WG Manager" 30 dias; IP conferido a cada 30 s, com 2 leituras iguais; contato após trocar chaves 30 s.
- Meta de memória: os dois serviços abaixo de 50 MB em repouso.

## Review Focus

1. **Navegador fechado durante a confirmação da troca**: a máquina volta sozinha, e a tela diz isso ao reabrir. Tarefa 11.
2. **VPS sem `systemd-run` ou com agendamento recusado**: a troca nem começa. Tarefa 11.
3. **IP de uma máquina desligada passa a ser de outro aparelho**: a regra não pode seguir o IP nem apontar para o intruso sem aviso. Tarefa 6.
4. **Porta coberta por uma regra antiga com lista ou faixa (`--dports 8010,8011`, `8000:8100`)**: conta como ocupada. Tarefa 5.
5. **Token do Cloudflare sem permissão de DNS**: o túnel muda, mas o DNS não; mostrar o que falta e permitir repetir sem duplicar. Tarefa 9.

## Contrato comum

Os tipos trocados entre helper, web e interface estão em `crates/protocol/src/network.rs` e `crates/network/src/types.rs`, e **prevalecem sobre os esboços das tarefas**. A API web tem só duas rotas: `GET /api/network` (devolve `NetworkView`) e `POST /api/network` (recebe `NetworkRequest`, com a revisão no corpo, e devolve `NetReply`). Elas substituem a lista de rotas e o `If-Match` da tarefa 12. O cliente do Cloudflare fica em um crate próprio, `cloudflare`.

## Estrutura de arquivos

```
crates/network/src/   lib.rs  types.rs  rules.rs  state.rs  wg.rs        puro, sem E/S
crates/helper/src/
  auth.rs             conferência de administrador (sai de ops.rs)
  run.rs              Runner: servidor e ssh
  vault.rs  store.rs  segredos e banco
  net/                mod.rs  ports.rs  follow.rs  vps.rs  guests.rs  cloudflare.rs  import.rs  takeover.rs
crates/legacy/src/    secrets.rs (leitura com segredos, só para o helper)
crates/lab/           testes com tráfego real em redes isoladas
crates/web/src/routes/network.rs
frontend/src/pages/network/  Ports.tsx  PortForm.tsx  Vps.tsx  VpsDetail.tsx  Cloudflare.tsx  Takeover.tsx
packaging/proxhaven-guest-task@.service   packaging/guest-tasks/{wireguard,cloudflared}.sh
```

---

### Task 1: Tipos e regras de rede

**Files:** Create `crates/network/{Cargo.toml,src/lib.rs,src/types.rs,src/rules.rs,src/state.rs}`, `crates/network/tests/{types,rules,state}.rs`, `crates/network/tests/fixtures/{host_legacy.txt,vps_nft.txt}`. Modify `Cargo.toml`.

**Interfaces — Produces:**
```rust
// Só se constroem com TryFrom<String>; serde passa pela mesma validação.
pub struct Name(String);      // 1..=60, sem caracteres de controle
pub struct Iface(String);     // ^[a-zA-Z0-9_.-]{1,15}$, não começa com '-'
pub struct Hostname(String);  // domínio ou IPv4, até 253, não começa com '-'
pub struct WgKey(String);     // base64 de 32 bytes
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
/// Entrada de `iptables-restore --noflush`: recria o conteúdo das três cadeias.
pub fn restore_input(chains: &Chains) -> String;

pub enum RuleState { Active, Partial, Missing, Disabled }
pub struct Snapshot { /* cadeias, ganchos, DNAT de terceiros */ }
impl Snapshot {
    pub fn parse(iptables_save: &str) -> Self;               // nat e filter
    pub fn state_of(&self, expected: &Chains, id: i64, enabled: bool) -> RuleState;
    pub fn unexpected(&self, expected: &Chains) -> Vec<i64>; // ids `pxh:` que não deveriam existir
    pub fn foreign(&self) -> &[ForeignRule];                 // { line, iface, protocol, ports: Vec<RangeInclusive<u16>>, target }
}
```

- [ ] **Step 1:** Testes em `types.rs`: cada tipo recusa vazio, `-o x`, `a\nb`, `a;b`, `$(x)`, acima do limite; `Hostname` aceita `vps.example.com` e `203.0.113.5`; o `serde_json` recusa os mesmos valores.
- [ ] **Step 2:** Testes em `rules.rs`, comparando o texto inteiro gerado:
  - direto: VPS recebe `-A PXH-PRE -i ens3 -p udp -m udp --dport 8010 -m comment --comment "pxh:15" -j DNAT --to-destination 192.0.2.5:8010`, mais `MASQUERADE` em `PXH-POST` e `ACCEPT` em `PXH-FWD`;
  - pelo servidor: VPS aponta para `gateway:porta_publica`; servidor, para `target:target_port`;
  - `Both` gera duas linhas por cadeia; desativada não gera nenhuma; `PXH-FWD` sempre começa com `RELATED,ESTABLISHED`;
  - `Host` sem `gateway` não gera linha, e `state_of` devolve `Missing`.
- [ ] **Step 3:** Testes em `state.rs` com as duas saídas reais anonimizadas (modos antigo e `nf_tables`, com e sem aspas nos comentários): ativa, parcial, ausente, gancho faltando → `Missing`; `foreign()` lê `--dport`, `--dports 8010,8011` e `8000:8100`, e ignora as cadeias `WGM-*`, `DOCKER` e `ts-*`.
- [ ] **Step 4:** Run `cargo test -p network` — Expected: FAIL (não compila). Implementar. Rodar de novo — Expected: PASS.
- [ ] **Step 5:** Commit: `feat(network): add validated types and firewall rules`

### Task 2: Executar no servidor e nas VPS

**Files:** Create `crates/helper/src/run.rs`, `crates/helper/tests/run.rs`. Modify `crates/helper/src/lib.rs`.

**Interfaces — Produces:**
```rust
pub struct Output { pub code: i32, pub stdout: String, pub stderr: String }
pub enum RunError { Unreachable, HostKeyChanged, HostKeyUnknown { key: String }, Denied, Timeout, Failed(Output) }
/// Scripts fixos, escolhidos por variante; parâmetros só pelos tipos da tarefa 1, via variáveis de ambiente no stdin.
pub enum Script { ReadState, ApplyChains(Chains), Persist, /* ampliado nas tarefas 7 e 11 */ }
pub trait Runner: Send + Sync { async fn run(&self, script: &Script, limit: Duration) -> Result<Output, RunError>; }
pub struct Local { pub shell: PathBuf }
pub struct Ssh { pub program: PathBuf, pub host: Hostname, pub port: PortNumber, pub user: Iface,
                 pub key: Secret, pub host_key: Option<String>, pub runtime_dir: PathBuf }
```
`Secret` é o de `pve-client`. O `ssh` usa `-F /dev/null -T -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=<temporário> -o ConnectTimeout=10 -- <host> sudo -n /bin/bash -s`, com o script no stdin. Chave e `known_hosts` ficam em `/run/proxhaven-helper` (`0700`), em arquivos `0600` apagados ao fim.

- [ ] **Step 1:** Testes com um `ssh` falso (script que grava argumentos e stdin): a chave não aparece nos argumentos; o arquivo da chave é `0600` durante o uso e não existe depois, inclusive com erro e tempo esgotado; identidade trocada → `HostKeyChanged`; sem identidade → `HostKeyUnknown`, sem executar o script.
- [ ] **Step 2:** Teste de `ReadState` com `Local`: devolve `iptables-save`, portas em uso (`ss -Htulnp`), `wg show all dump` **sem a chave privada** (linha de interface removida no próprio script) e `ip_forward`.
- [ ] **Step 3:** `cargo test -p helper --test run` — FAIL, implementar, PASS.
- [ ] **Step 4:** Commit: `feat(helper): run fixed scripts locally and over ssh`

### Task 3: Segredos e banco do helper

**Files:** Create `crates/helper/src/{vault.rs,store.rs}`, `crates/helper/tests/store.rs`.

**Interfaces — Produces:**
```rust
impl Vault { pub fn open(key_file: &Path) -> Result<Self, VaultError>;   // cria 0600 se não existir E o banco for novo
             pub fn seal(&self, owner: &str, plain: &Secret) -> Vec<u8>; // nonce aleatório ‖ texto cifrado; `owner` autenticado
             pub fn open_sealed(&self, owner: &str, sealed: &[u8]) -> Result<Secret, VaultError>; }
pub struct Store;  // SQLite, migrações por user_version como em web/src/db.rs
// tabelas: meta(revision), vps, peers, forwards, cf_accounts, cf_tunnels, cf_routes, audit, takeover
impl Store { pub fn open(dir: &Path, vault: Vault) -> Result<Self, StoreError>;
             pub fn revision(&self) -> u64;
             /// Recusa com `Stale` se `expected` não for a revisão atual; aumenta a revisão ao confirmar.
             pub fn change<T>(&self, expected: u64, f: impl FnOnce(&Transaction) -> Result<T, StoreError>) -> Result<T, StoreError>;
             pub fn audit(&self, user: &str, action: &str, target: &str, result: &str); }
```
`owner` é `"<tabela>:<id>:<campo>"`: um segredo copiado para outra linha não abre.

- [ ] **Step 1:** Testes: ida e volta; um byte alterado ou `owner` diferente falha; chave perdida com banco existente é erro claro e **não** cria outra; o arquivo do banco não contém o segredo em texto; permissões `0600`/`0700`; `change` com revisão antiga → `Stale` e nada gravado; `Debug` dos tipos não mostra segredo.
- [ ] **Step 2:** FAIL, implementar, PASS. Commit: `feat(helper): add encrypted network store`

### Task 4: Pedidos de rede no socket

**Files:** Create `crates/helper/src/auth.rs`, `crates/helper/src/net/mod.rs`, `crates/helper/tests/network.rs`. Modify `crates/protocol/src/lib.rs`, `crates/helper/src/{lib,main,ops,server}.rs`.

**Interfaces — Produces:**
```rust
Request::Network { auth: TicketWire, revision: Option<u64>, op: NetOp }   // enum fechado, deny_unknown_fields
Response::Network(NetReply)
pub enum NetOp { Show, /* Ports: */ SaveForward(ForwardInput), RemoveForward { id: i64 }, Reapply { vps: Option<i64> }, /* tarefas 7 a 11 */ }
pub struct NetworkView { pub revision: u64, pub vps: Vec<VpsView>, pub forwards: Vec<ForwardView>, pub accounts: Vec<AccountView>,
                         pub tunnels: Vec<TunnelView>, pub takeover: TakeoverView }   // sem segredos, só `has_*`
HelperError += Stale, Unreachable, HostKeyChanged, Conflict, Busy, LegacyActive
Response::Error { code, detail: Option<String> }
```
`CALL_TIMEOUT` passa a depender da operação: 30 s, ou 180 s nas que instalam ou trocam. `Config` ganha `state_dir`, `key_file`, `runtime_dir`, `ssh_program`, `cloudflare_url`.

- [ ] **Step 1:** Testes: usuário sem `Sys.Modify` recebe `Forbidden` em **todas** as variantes de `NetOp` (o teste percorre a lista e falha se uma variante nova não estiver nela); campo desconhecido → `BadRequest`; `Show` em banco novo devolve listas vazias; nenhuma resposta contém os segredos gravados; duas mudanças simultâneas com a mesma revisão → uma `Stale`; toda mudança gera uma linha de auditoria, inclusive as recusadas; com o WG Manager instalado e sem troca concluída, toda mudança fora da troca → `LegacyActive`.
- [ ] **Step 2:** FAIL, implementar (mudanças em fila por um `tokio::sync::Mutex`), PASS. Commit: `feat(helper): add the network protocol`

### Task 5: Portas

**Files:** Create `crates/helper/src/net/ports.rs`, `crates/helper/tests/ports.rs`, `crates/lab/{Cargo.toml,tests/traffic.rs,setup.sh}`. Modify `.github/workflows/ci.yml`.

**Interfaces**
- Consumes: `vps_chains`, `host_chains`, `Snapshot`, `Runner`, `Store::change`.
- Produces:
```rust
pub struct ForwardInput { pub id: Option<i64>, pub vps: i64, pub port: PortNumber, pub protocol: Protocol,
    pub target: Target, pub target_port: PortNumber, pub path: Option<Path>, pub description: Option<Name>, pub enabled: bool }
pub enum Target { Guest { vmid: u32 }, Address { ip: Ipv4Addr } }
pub struct ForwardView { /* campos acima */ pub address: Ipv4Addr, pub path: Path, pub on_vps: Seen, pub on_host: Option<Seen>, pub reach: Reach }
pub enum Seen { State(RuleState), NoAnswer }
pub enum Reach { Open, Closed, NotTestable, Untested }
pub async fn apply(ctx: &Net, vps: i64) -> Result<(), NetError>;  // VPS e depois servidor
```
Ordem de `SaveForward`: validar → ler o estado atual → conferir ocupação → aplicar na VPS → aplicar no servidor → gravar no arquivo de regras → confirmar o banco. Falha no servidor reaplica o conjunto anterior na VPS.

- [ ] **Step 1:** Testes com `Runner` falso em memória:
  - caminho automático: `Direct` se a máquina é participante daquela VPS; senão, `Host`; sem `gateway` → erro `network.no_gateway`;
  - porta ocupada por programa, por outra regra, por regra de terceiro com lista ou com faixa → `Conflict`, com quem ocupa em `detail`; tcp e udp não conflitam entre si;
  - duas VPS com a mesma porta pelo servidor funcionam se as interfaces WireGuard forem diferentes;
  - VPS sem resposta → `Unreachable` e banco intacto; falha no servidor → VPS restaurada e banco intacto; se a restauração também falhar, a regra é gravada como `Partial`;
  - regra apagada por fora aparece como `Missing` e só volta com `Reapply`, nunca sozinha;
  - depois de criar, porta TCP é testada pelo endereço público: abriu → `Open`; não abriu → `Closed`, e a regra continua salva; UDP → `NotTestable`;
  - destino que é o próprio servidor, o `gateway` ou `127.0.0.0/8` é recusado.
- [ ] **Step 2:** FAIL, implementar, PASS.
- [ ] **Step 3:** Laboratório: `setup.sh` cria com `ip netns` e `wg` quatro redes (`internet`, `vps`, `host`, `guest`). Testes `#[ignore]`, executados na CI com `cargo test -p lab -- --ignored` em um trabalho `network` com `sudo`, nos dois modos do `iptables`: tcp e udp chegam pelos dois caminhos; regra removida para de funcionar; regra antiga com a mesma porta e outro destino não recebe tráfego; reiniciar pelo arquivo gravado mantém tudo; regras de terceiros continuam idênticas.
- [ ] **Step 4:** Expected na CI: `network` passa. Commit: `feat(helper): manage port forwards`

### Task 6: Seguir o IP da máquina

**Files:** Create `crates/helper/src/net/follow.rs`, `crates/helper/tests/follow.rs`.

**Interfaces — Produces:**
```rust
pub struct Sighting { pub vmid: u32, pub mac: [u8; 6], pub ip: Ipv4Addr }
pub trait Sightings { async fn read(&self) -> Vec<Sighting>; }  // real: MAC de /etc/pve/{lxc,qemu-server}/*.conf × `ip neigh` e endereço fixo
pub enum Decision { Keep, Wait, Move(Ipv4Addr), Warn(FollowIssue) }
pub enum FollowIssue { OutsideLan, AddressTaken { vmid: Option<u32> }, NotSeen }
pub fn decide(current: Ipv4Addr, seen: &[Sighting], last: Option<Ipv4Addr>, lan: &Lan, vmid: u32) -> Decision;
```
Não usa ticket nem altera o Proxmox. Roda a cada 30 s, só se houver regra com `Target::Guest` pelo servidor.

- [ ] **Step 1:** Testes de `decide`: mesmo IP → `Keep`; IP novo uma vez → `Wait`; duas vezes → `Move`; fora da rede, igual ao do servidor ou do roteador → `OutsideLan`; IP atual visto com outro MAC → `AddressTaken`, sem mover; máquina desligada → `Keep`; duas máquinas com o mesmo IP → `AddressTaken`.
- [ ] **Step 2:** Teste do ciclo: `Move` reaplica só o servidor e grava auditoria com o usuário `sistema`; falha ao aplicar mantém o IP antigo e tenta de novo.
- [ ] **Step 3:** FAIL, implementar, PASS. Commit: `feat(helper): keep forwards pointing at their guest`

### Task 7: VPS e WireGuard

**Files:** Create `crates/network/src/wg.rs`, `crates/helper/src/net/vps.rs`, `crates/network/tests/wg.rs`, `crates/helper/tests/vps.rs`. Modify `crates/helper/src/run.rs`, `crates/lab/tests/traffic.rs`.

**Interfaces — Produces:**
```rust
pub fn keypair() -> (Secret, WgKey);
pub fn free_address(used: &[Ipv4Net], server: Ipv4Net) -> Option<Ipv4Net>;
pub fn free_subnet(taken: &[Ipv4Net]) -> Option<Ipv4Net>;            // 10.N.0.0/24
pub fn parse_dump(text: &str) -> Vec<PeerSeen>;                      // { key, endpoint, allowed, handshake, rx, tx }
pub fn add_peer(conf: &str, peer: &PeerConf) -> String;              // preserva o resto do arquivo
pub fn remove_peer(conf: &str, key: &WgKey) -> String;
NetOp += AddVps { name, host, port, user, key: SecretText }, TrustHostKey { id, key }, DetectVps { id }, InstallWireguard { id },
         ConnectHost { id }, RemoveVps { id, forwards: Vec<i64> }, AddDevice { vps, name }, RemovePeer { vps, key }, RotateKeys { id }
NetReply += DeviceConfig { text: SecretText }   // resposta única de AddDevice
```
`SecretText` serializa o valor, mas o `Debug` mostra `***`.

- [ ] **Step 1:** Testes de `wg.rs`: endereço livre considera os participantes **vistos na VPS**; sub-rede não se sobrepõe às rotas do servidor; `remove_peer` e `add_peer` preservam comentários, `PostUp` e outros participantes; chave pública derivada confere com um par conhecido.
- [ ] **Step 2:** Testes de `vps.rs`: primeira conexão devolve a identidade para confirmar e nada é executado antes; `DetectVps` em VPS já configurada não altera nada; toda escrita em `/etc/wireguard` cria antes uma cópia `.pxh-<data>`; `RemoveVps` recusa se `forwards` não for exatamente a lista ativa; `AddDevice` não grava a chave privada do aparelho.
- [ ] **Step 3:** Testes no laboratório: instalar do zero, conectar o servidor, adicionar aparelho e receber tráfego; `RotateKeys` mantém o túnel, e com a VPS recusando a chave nova volta à anterior em até 30 s.
- [ ] **Step 4:** FAIL, implementar, PASS. Commit: `feat(helper): manage VPS and WireGuard`

### Task 8: Tarefas dentro de containers

**Files:** Create `packaging/proxhaven-guest-task@.service`, `packaging/guest-tasks/{wireguard,cloudflared}.sh`, `crates/helper/src/net/guests.rs`, `crates/helper/tests/guests.rs`, `packaging/test-guest-tasks.sh`. Modify `crates/web/Cargo.toml` (arquivos do pacote), `.github/workflows/package.yml`.

**Interfaces — Produces:**
```rust
pub enum GuestTask { InstallWireguard { vps: i64 }, RemoveWireguard, InstallCloudflared { tunnel: i64 }, RemoveCloudflared }
NetOp += RunGuestTask { vmid: u32, task: GuestTask }
pub struct TaskView { pub id: Uuid, pub vmid: u32, pub state: TaskState, pub log: Vec<String> }  // log sem segredos
```
O helper grava os parâmetros em `/run/proxhaven-helper/tasks/<uuid>` (`0600`) e inicia `proxhaven-guest-task@<uuid>`. A unidade chama `pct exec <vmid> -- bash -s` com o script do pacote; segredos vão pelo stdin.

- [ ] **Step 1:** Testes com `systemctl` e `pct` falsos: só containers ligados com Debian ou Ubuntu; VM → `network.guest_unsupported`, com a opção de criar um aparelho externo; um `cloudflared` já instalado com **outro** túnel exige confirmação; parâmetros apagados ao fim, também em erro; segredo ausente do log; uma tarefa por máquina.
- [ ] **Step 2:** `packaging/test-guest-tasks.sh`: os scripts rodam duas vezes seguidas em um container Debian descartável, com o mesmo resultado; `bash -n` e `shellcheck` sem avisos.
- [ ] **Step 3:** FAIL, implementar, PASS. Commit: `feat(helper): install WireGuard and cloudflared in containers`

### Task 9: Cloudflare

**Files:** Create `crates/helper/src/net/cloudflare.rs`, `crates/helper/tests/cloudflare.rs`, `crates/cf-mock/` (servidor simulado, só para testes).

**Interfaces — Produces:**
```rust
pub struct Cloudflare { /* url, token */ }
impl Cloudflare { pub async fn verify(&self) -> Result<Vec<Grant>, CfError>;  // Grant::{Tunnels, Dns}
    pub async fn tunnels(&self) -> …; pub async fn ingress(&self, tunnel) -> Ingress; pub async fn put_ingress(&self, tunnel, &Ingress) -> …;
    pub async fn dns(&self, host: &Hostname) -> Option<Record>; /* criar, trocar e apagar registro */ }
pub enum CfError { Denied(Grant), NotFound, Limited, Unreachable, Api(String) }
NetOp += AddAccount { name, account, token: SecretText }, RemoveAccount { id }, SaveRoute(RouteInput), RemoveRoute { tunnel, host },
         CreateTunnel { account, name, vmid }, AdoptTunnel { account, id, place: Place }, RemoveTunnel { id }
RouteInput { tunnel: i64, host: Hostname, service: Service, replace_dns: bool }   // Service: http|https|tcp|ssh|rdp + destino + porta
RouteView { .., origin: Panel | Outside, dns: Ok | Missing | Elsewhere { to: String }, shadowed: bool }
```
`Ingress` guarda o JSON original e só altera a entrada pedida; a última regra (`http_status:404`) continua no fim.

- [ ] **Step 1:** Testes com `cf-mock`: entradas e opções desconhecidas são preservadas; DNS apontando para outro lugar → `Conflict`, e só muda com `replace_dns`; DNS de outro destino não é apagado; token sem DNS → a rota fica com `dns: Missing`, e repetir não duplica; zona de três partes (`a.example.com.br`) é encontrada; endereço repetido → `shadowed`; 429 → `Limited`; a API recusa o token → ele não aparece no erro.
- [ ] **Step 2:** Teste: `RemoveTunnel` exige nenhuma rota e para o `cloudflared` antes.
- [ ] **Step 3:** FAIL, implementar, PASS. Commit: `feat(helper): manage Cloudflare tunnels`

### Task 10: Importar e conferir

**Files:** Create `crates/legacy/src/secrets.rs`, `crates/helper/src/net/import.rs`, `crates/helper/tests/import.rs`. Modify `crates/legacy/src/{lib,reader,report}.rs`, `crates/legacy/tests/report.rs`.

**Interfaces — Produces:**
```rust
pub fn read_secrets(path: &Path) -> Result<LegacySecrets, LegacyError>;  // só o helper usa; Debug com ***
pub struct Finding { pub id: String, pub kind: FindingKind, pub choices: Vec<Choice>, pub choice: Choice }
pub enum FindingKind { DisabledButActive, NotRegistered, DifferentTarget { registered, active }, HiddenOldRule, NeverConnectedPeer,
                       UnknownTunnel, TunnelWithoutGuest, RouteWithoutTunnel, UnknownTarget, SitesNotSupported { count: u32 } }
pub enum Choice { Import, Leave, RemoveLater }   // padrão: Leave
NetOp += Inspect, Decide { finding: String, choice: Choice }
```
`Issue` ganha `HostRuleDifferentTarget` e `RouteWithoutTunnel`; `KnownGuest` ganha `wg_ips`, vindo dos participantes e do `vmid` das regras.

- [ ] **Step 1:** Testes com a base fictícia ampliada: destino na VPN ligado a uma VM pelo `vmid` não é "desconhecido"; mesma porta com outro destino aparece; rota sem túnel é explicada; sobras desativadas, regra antiga escondida e participante que nunca conectou aparecem, com `Leave`; sites cadastrados exigem confirmação; importar duas vezes não duplica; `ids` das regras preservados; chave SSH lida do caminho cadastrado, só dentro da pasta do WG Manager e sem seguir links.
- [ ] **Step 2:** Teste: depois de importar, as cadeias geradas equivalem às `WGM-*` da saída real anonimizada, trocando apenas nomes e comentários.
- [ ] **Step 3:** FAIL, implementar, PASS. Commit: `feat(helper): import the WG Manager setup`

### Task 11: A troca e a volta

**Files:** Create `crates/helper/src/net/takeover.rs`, `crates/helper/tests/takeover.rs`. Modify `crates/helper/src/run.rs`, `crates/lab/tests/traffic.rs`.

**Interfaces — Produces:**
```rust
pub enum Stage { Idle, Inspected, BackedUp, Stopped, Trying { place: Place, until: SystemTime }, RolledBack { place: Place, why: String },
                 Done { until_undo: SystemTime }, Undone }
pub enum Place { Vps(i64), Host }
NetOp += BackUp, StopLegacy, Take { place: Place }, Keep { place: Place }, GiveBack { place: Place }, UndoTakeover, RemoveLeftovers { findings: Vec<String> }, CleanUp
Script += Arm { seconds }, Swap, Disarm, Restore, ArmCheck
```
`Arm` agenda na própria máquina, com `systemd-run --on-active`, um script que religa `WGM-*` e desliga `PXH-*`. `Swap` troca os ganchos em um único `iptables-restore --noflush` por tabela: primeiro `filter`, depois `nat`. O arquivo de regras só é gravado em `Keep`. As cadeias `WGM-*` ficam sem gancho.

- [ ] **Step 1:** Testes da sequência com `Runner` falso: nenhuma etapa pode ser pulada; `Take` recusa sem cópia conferida ou com o WG Manager ativo; `ArmCheck` falho → nada é trocado; `Arm` sempre antes de `Swap`; conexão perdida depois de `Swap` → `Trying` e, vencido o prazo, o estado lido decide `RolledBack`; helper reiniciado no meio retoma pelo estado real; `Keep` depois do prazo é recusado.
- [ ] **Step 2:** Teste da comparação antes e depois: serviço que já não respondia não é falha; um que respondia e parou → volta automática; UDP → "confira você".
- [ ] **Step 3:** Testes no laboratório, nos dois modos do `iptables`: conexão TCP aberta sobrevive à troca e à volta; durante 200 trocas seguidas, nenhum pacote chega ao destino da regra antiga escondida; matar o helper após `Swap` → a volta acontece; reiniciar antes de `Keep` → valem as antigas; `UndoTakeover` restaura os ganchos e reativa o serviço.
- [ ] **Step 4:** Testes: `UndoTakeover` lista as mudanças feitas depois e recusa após 30 dias; `RemoveLeftovers` só aceita linhas marcadas `RemoveLater` e ainda idênticas; `CleanUp` só depois do prazo.
- [ ] **Step 5:** FAIL, implementar, PASS. Commit: `feat(helper): take over from WG Manager with automatic rollback`

### Task 12: API da rede

**Files:** Create `crates/web/src/routes/network.rs`, `crates/web/tests/network.rs`. Modify `crates/web/src/{routes/mod,overview,error}.rs`, `crates/web/tests/{common/mod,logs}.rs`.

**Interfaces — Produces** (corpo e resposta usam os tipos de `protocol`; mudanças levam `If-Match: <revision>`):
```
GET  /api/network                      POST|PUT|DELETE /api/network/forwards[/{id}]     POST /api/network/reapply
POST /api/network/vps[/{id}/{trust|detect|install|connect|rotate}]   DELETE /api/network/vps/{id}
POST|DELETE /api/network/vps/{id}/peers      POST /api/network/guests/{vmid}/tasks      GET /api/network/tasks/{id}
POST|DELETE /api/network/cloudflare/{accounts|tunnels|routes}        POST /api/network/takeover/{etapa}
```
Códigos novos: `network.stale` 409, `network.port_in_use` 409, `network.unreachable` 502, `network.host_key_changed` 409, `network.no_gateway` 409, `network.guest_unsupported` 422, `network.cloudflare_denied` 502, `network.dns_elsewhere` 409, `network.takeover_order` 409, `network.legacy_active` 409.
`Overview.external` passa a vir do helper depois da troca e continua vindo do WG Manager antes dela. Alertas novos: `network.rule_missing`, `network.vps_silent`, `network.tunnel_down`, `network.address_taken`, `network.legacy_running` (WG Manager religado depois da troca).

- [ ] **Step 1:** Testes: sem sessão 401; sem CSRF 403; usuário limitado 403 em todas as rotas; `If-Match` ausente ou antigo → 409; cada código acima chega à resposta; resposta de aparelho novo com `Cache-Control: no-store`; nenhum segredo em respostas ou logs, com os do teste `logs.rs` ampliados; a visão geral usa a fonte certa antes e depois da troca.
- [ ] **Step 2:** FAIL, implementar, PASS. Commit: `feat(web): expose the network API`

### Task 13: Telas de Portas e VPS

**Files:** Create `frontend/src/pages/network/{Ports,PortForm,Vps,VpsDetail}.tsx`, `frontend/src/pages/network/network.test.tsx`. Modify `frontend/src/{App,Layout}.tsx`, `frontend/src/api/{client,types}.ts`, `frontend/src/i18n/*.json`, `frontend/src/test/data.ts`.

**Interfaces — Produces:** rotas `/network/ports`, `/network/vps`, `/network/vps/:id`; `useNetwork(): { view, reload, change }`, em que `change` envia a revisão e, com `network.stale`, recarrega e mostra o que mudou.

- [ ] **Step 1:** Testes: **Rede** só aparece para administradores; o formulário sugere a máquina, não o IP; "Sem resposta" nunca usa a cor de ativa; porta em uso mostra por quem; UDP mostra "não dá para testar daqui"; porta TCP fechada lembra de liberar no provedor; antes da troca, a área é só leitura e leva à tela da troca; erro ao salvar mantém o que foi digitado; remover pede confirmação com porta e máquina; identidade trocada explica o risco e não oferece "ignorar"; a configuração do aparelho avisa que só aparece uma vez e some ao sair.
- [ ] **Step 2:** FAIL, implementar no visual da entrega 1, PASS; chaves iguais nos três idiomas. Commit: `feat(ui): add ports and VPS screens`

### Task 14: Telas do Cloudflare, da máquina e avisos

**Files:** Create `frontend/src/pages/network/Cloudflare.tsx`. Modify `frontend/src/pages/{Guest,Home,Machines}.tsx`, testes e idiomas.

- [ ] **Step 1:** Testes: rota "criada fora do painel" não tem botão de apagar sem confirmação extra; DNS em outro lugar mostra para onde aponta antes de trocar; token mostra o que falta; a página da máquina lista portas, túneis e endereços com ações só para administradores; cada aviso novo leva à tela certa.
- [ ] **Step 2:** FAIL, implementar, PASS. Commit: `feat(ui): add Cloudflare and guest network details`

### Task 15: Tela da troca

**Files:** Create `frontend/src/pages/network/Takeover.tsx`, `frontend/src/pages/network/takeover.test.tsx`. Remove `frontend/src/pages/Migration.tsx` e seu teste; `/migration` redireciona para `/network/takeover`.

- [ ] **Step 1:** Testes: uma etapa por vez, sempre dizendo o que muda; contagem regressiva com "Manter" e "Voltar agora"; recarregar a página durante a contagem mantém o tempo certo; voltou sozinha → explica e permite tentar de novo; "Voltar ao WG Manager" lista as mudanças que deixam de valer e a data limite; a remoção de sobras mostra as linhas exatas; foco e leitor de tela anunciam a contagem só em 60, 30 e 10 s.
- [ ] **Step 2:** FAIL, implementar, PASS. Commit: `feat(ui): guide the takeover`

### Task 16: Pacote e cenários completos

**Files:** Modify `packaging/proxhaven-helper.service`, `packaging/debian/{postinst,postrm}`, `packaging/test-package.sh`, `e2e/run.sh`, `Cargo.toml` (versão `0.2.0`), `README.md`. Create `e2e/tests/network.spec.ts`, `e2e/tests/takeover.spec.ts`.

Unidade do helper: `StateDirectory=proxhaven-helper` (`0700`), `RuntimeDirectory=proxhaven proxhaven-helper`, `ReadWritePaths=/etc/wireguard /etc/iptables /etc/sysctl.d`, `After=netfilter-persistent.service`. Continua com `NoNewPrivileges`, `ProtectSystem=strict` e só `CAP_NET_ADMIN` e `CAP_NET_RAW`. Dependências novas: `openssh-client`, `wireguard-tools`, `iptables-persistent`.

- [ ] **Step 1:** Testes do pacote: atualizar da `0.1.0` (baixada do artefato da entrega 1) mantém dados; o usuário `proxhaven` não lê banco, chave nem pasta do helper; `remove` mantém regras e dados; `purge` recusa apagar a chave enquanto houver regras `PXH-*` ativas e diz como proceder.
- [ ] **Step 2:** Cenários no navegador, em 3 idiomas, 1440 e 390 px, com acessibilidade: criar, editar e remover porta; adicionar VPS; rota do Cloudflare; troca completa, com volta automática e com "Voltar ao WG Manager".
- [ ] **Step 3:** Suíte completa, `clippy`, `cargo audit`, `cargo deny` e CI. Expected: tudo passa; memória em repouso abaixo de 50 MB no teste do pacote.
- [ ] **Step 4:** Commit: `feat: package the network features as 0.2.0`

### Task 17: Validação real

Cada passo que muda algo no servidor ou nas VPS pede autorização no momento. Antes de cada um, dizer o que muda e como voltar.

- [ ] **Step 1:** Anotar o estado do servidor e das duas VPS: regras, túneis, portas que respondem e domínios que respondem.
- [ ] **Step 2:** Atualizar o pacote para `0.2.0`. Conferir que nada de rede mudou e que a entrega 1 continua funcionando.
- [ ] **Step 3:** **Conferir**, só leitura, e decidir com o usuário cada diferença.
- [ ] **Step 4:** Cópias de segurança; conferir que abrem.
- [ ] **Step 5:** Ensaio na VPS sem portas cadastradas: assumir, **deixar a volta automática acontecer**, assumir de novo e manter.
- [ ] **Step 6:** Na outra VPS e no servidor, em horário combinado: assumir, testar as portas TCP, o usuário confere as UDP, e manter.
- [ ] **Step 7:** Testar "Voltar ao WG Manager" e refazer a troca.
- [ ] **Step 8:** Criar e remover uma porta de teste. Uma rota de teste no Cloudflare, se o usuário autorizar.
- [ ] **Step 9:** Com autorização, reiniciar o servidor e conferir que tudo volta. Medir a memória.
- [ ] **Step 10:** Registrar em `docs/validacao-entrega-2.md`, sem IPs, domínios nem nomes. Commit: `docs: record the delivery 2 validation`

## Cobertura do design

| Seção do design | Tarefas |
|---|---|
| 4. Arquitetura | 2, 4, 8, 16 |
| 5. Segredos | 3, 4, 12 |
| 6. Portas | 1, 5, 6, 13 |
| 7. VPS e WireGuard | 7, 8, 13 |
| 8. Cloudflare | 9, 14 |
| 9. Sites (só o aviso) | 10 |
| 10. A troca | 10, 11, 15 |
| 11. Telas | 13, 14, 15 |
| 12. Falhas | 3, 4, 5, 11 |
| 13. Testes | 5, 11, 16 |
| 14. Pronto quando | 16, 17 |
