// Espelho de `crates/protocol/src/network.rs`. Datas em segundos desde 1970 (UTC).

export type Protocol = 'tcp' | 'udp' | 'both';
export type Path = 'direct' | 'host';
export type Target = { kind: 'guest'; vmid: number } | { kind: 'address'; ip: string };

export interface ForwardInput {
  /** `null` cria; com valor, altera. */
  id: number | null;
  vps: number;
  port: number;
  protocol: Protocol;
  target: Target;
  target_port: number;
  /** `null` deixa o ProxHaven escolher. */
  path: Path | null;
  description: string | null;
  enabled: boolean;
}

export type Seen = 'active' | 'partial' | 'missing' | 'disabled' | 'no_answer';
export type Reach = 'open' | 'closed' | 'not_testable' | 'untested';

export interface ForwardView {
  id: number;
  vps: number;
  port: number;
  protocol: Protocol;
  target: Target;
  target_port: number;
  path: Path;
  path_fixed: boolean;
  description: string | null;
  enabled: boolean;
  address: string;
  on_vps: Seen;
  /** `null` quando o caminho não passa pelo servidor. */
  on_host: Seen | null;
  reach: Reach;
}

export type VpsState = 'untrusted' | 'no_wireguard' | 'not_connected' | 'ready' | 'no_answer' | 'host_key_changed' | 'denied';
export type PeerRole = { kind: 'host' } | { kind: 'guest'; vmid: number } | { kind: 'device' } | { kind: 'unknown' };

export interface PeerView {
  key: string;
  name: string | null;
  address: string;
  role: PeerRole;
  last_seen: number | null;
  rx: number;
  tx: number;
}

export interface VpsView {
  id: number;
  name: string;
  host: string;
  port: number;
  user: string;
  state: VpsState;
  /** Identidade SSH apresentada e ainda não confirmada. */
  seen_host_key: string | null;
  address: string | null;
  gateway: string | null;
  public: string | null;
  checked_at: number | null;
  peers: PeerView[];
}

export type GuestTask =
  | { task: 'install_wireguard'; vps: number }
  | { task: 'remove_wireguard' }
  | { task: 'install_cloudflared'; tunnel: number; replace: boolean }
  | { task: 'remove_cloudflared' };

export interface TaskView {
  id: string;
  vmid: number;
  state: 'running' | 'done' | 'failed';
  log: string[];
}

export type Grant = 'tunnels' | 'dns';

export interface AccountView {
  id: number;
  name: string;
  /** Permissões que faltam ao token. `null` se ainda não foi conferido. */
  missing: Grant[] | null;
}

export type TunnelPlace = { kind: 'guest'; vmid: number } | { kind: 'host' } | { kind: 'unknown' };
export type TunnelState = 'healthy' | 'degraded' | 'down' | 'inactive' | 'unknown';
export type Scheme = 'http' | 'https' | 'tcp' | 'ssh' | 'rdp';

export interface Service {
  scheme: Scheme;
  host: string;
  port: number;
}

export interface RouteInput {
  tunnel: number;
  host: string;
  service: Service;
  /** Confirma a troca de um registro DNS que aponta para outro lugar. */
  replace_dns: boolean;
}

export type DnsState = { state: 'ok' } | { state: 'missing' } | { state: 'elsewhere'; to: string } | { state: 'unknown' };

export interface RouteView {
  host: string;
  service: string;
  /** `null` quando o painel não sabe editar este serviço. */
  editable: Service | null;
  outside: boolean;
  dns: DnsState;
  shadowed: boolean;
}

export interface TunnelView {
  /** `null` em túneis encontrados no Cloudflare e ainda não adotados. */
  id: number | null;
  account: number;
  tunnel: string;
  name: string;
  place: TunnelPlace;
  state: TunnelState;
  routes: RouteView[];
}

export type NetIssue =
  | { code: 'rule_missing'; forward: number }
  | { code: 'vps_silent'; vps: number }
  | { code: 'tunnel_down'; tunnel: number }
  | { code: 'address_taken'; forward: number; vmid: number | null }
  | { code: 'address_outside_lan'; forward: number }
  | { code: 'legacy_running' };

export type Stage =
  | { stage: 'not_needed' | 'idle' | 'inspected' | 'backed_up' | 'stopped' | 'undone' }
  | { stage: 'done'; undo_until: number };

export type Place = { kind: 'vps'; id: number } | { kind: 'host' };

export type PlaceState =
  | { state: 'legacy' }
  | { state: 'trying'; until: number }
  | { state: 'taken' }
  | { state: 'rolled_back'; reason: 'expired' | 'asked' | 'check_failed' };

export interface PortCheck {
  forward: number;
  before: Reach;
  after: Reach;
}

export interface PlaceView {
  place: Place;
  name: string;
  state: PlaceState;
  checks: PortCheck[];
}

export type Choice = 'leave' | 'import' | 'remove_later' | 'accept';

export type FindingKind =
  | { code: 'disabled_but_active'; port: number; protocol: Protocol }
  | { code: 'not_registered'; port: number; protocol: Protocol; target: string }
  | { code: 'different_target'; port: number; protocol: Protocol; registered: string; active: string }
  | { code: 'hidden_old_rule'; port: number; protocol: Protocol; target: string }
  | { code: 'never_connected_peer'; address: string }
  | { code: 'unknown_tunnel'; tunnel: string }
  | { code: 'tunnel_without_guest'; name: string }
  | { code: 'route_without_tunnel'; host: string }
  | { code: 'unknown_target'; port: number; target: string }
  | { code: 'sites_not_supported'; count: number };

export interface Finding {
  id: string;
  what: FindingKind;
  place: Place | null;
  /** Linha exata do `iptables`, quando houver. */
  line: string | null;
  choices: Choice[];
  /** `null` enquanto ninguém decidiu. */
  choice: Choice | null;
}

export interface TakeoverView {
  stage: Stage;
  findings: Finding[];
  /** Na ordem em que devem ser assumidos. */
  places: PlaceView[];
  changes_since: string[];
}

export interface NetworkView {
  revision: number;
  /** `false` enquanto o WG Manager for o dono da rede. */
  editable: boolean;
  vps: VpsView[];
  forwards: ForwardView[];
  accounts: AccountView[];
  tunnels: TunnelView[];
  issues: NetIssue[];
  takeover: TakeoverView;
}

export type NetOp =
  | { op: 'show' }
  | { op: 'save_forward'; forward: ForwardInput }
  | { op: 'remove_forward'; id: number }
  | { op: 'reapply'; vps: number | null }
  | { op: 'add_vps'; name: string; host: string; port: number; user: string; key: string }
  | { op: 'trust_host_key'; id: number; key: string }
  | { op: 'detect_vps'; id: number }
  | { op: 'install_wireguard'; id: number }
  | { op: 'connect_host'; id: number }
  | { op: 'remove_vps'; id: number; forwards: number[] }
  | { op: 'add_device'; vps: number; name: string }
  | { op: 'remove_peer'; vps: number; key: string }
  | { op: 'rotate_keys'; id: number }
  | { op: 'run_guest_task'; vmid: number; task: GuestTask }
  | { op: 'show_task'; id: string }
  | { op: 'add_account'; name: string; account: string; token: string }
  | { op: 'remove_account'; id: number }
  | { op: 'create_tunnel'; account: number; name: string; vmid: number | null }
  | { op: 'adopt_tunnel'; account: number; tunnel: string; place: TunnelPlace }
  | { op: 'remove_tunnel'; id: number }
  | { op: 'save_route'; route: RouteInput }
  | { op: 'remove_route'; tunnel: number; host: string }
  | { op: 'inspect' }
  | { op: 'decide'; finding: string; choice: Choice }
  | { op: 'back_up' }
  | { op: 'stop_legacy' }
  | { op: 'take' | 'keep' | 'give_back'; place: Place }
  | { op: 'undo_takeover' }
  | { op: 'remove_leftovers'; findings: string[] }
  | { op: 'clean_up' };

export interface NetworkRequest {
  revision: number | null;
  op: NetOp;
}

export type NetReply =
  | { reply: 'view'; view: NetworkView }
  /** Única vez em que a configuração do aparelho aparece. */
  | { reply: 'device'; text: string; view: NetworkView }
  | { reply: 'task'; task: TaskView };
