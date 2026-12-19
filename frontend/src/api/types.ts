export type GuestKind = 'lxc' | 'qemu';
export type PowerAction = 'start' | 'shutdown' | 'reboot' | 'stop';

export interface GuestRef {
  node: string;
  kind: GuestKind;
  vmid: number;
}

export interface Guest extends GuestRef {
  name: string;
  running: boolean;
  cpu: number;
  cores: number;
  mem: number;
  mem_max: number;
  disk: number | null;
  disk_max: number;
  uptime: number;
  template: boolean;
}

export interface GuestRow extends Guest {
  ip: string | null;
  onboot: boolean;
}

export interface Node {
  name: string;
  online: boolean;
  cpu: number;
  threads: number;
  mem: number;
  mem_max: number;
  uptime: number;
  version: string;
}

export interface Storage {
  node: string;
  name: string;
  used: number;
  total: number;
  active: boolean;
}

export interface Alert {
  code:
    | 'guest.disk_high'
    | 'storage.high'
    | 'guest.should_run'
    | 'migration.issues'
    | 'network.rule_missing'
    | 'network.vps_silent'
    | 'network.tunnel_down'
    | 'network.address_taken'
    | 'network.address_outside_lan'
    | 'network.legacy_running';
  subject: string;
  value: number | null;
  guest: GuestRef | null;
}

export interface ExternalRule {
  port: number;
  protocols: string[];
  server: string | null;
  target: string | null;
  target_port: number | null;
  description: string | null;
  enabled: boolean;
  vmid: number | null;
}

export interface ExternalRoute {
  url: string;
  service: string;
  tunnel: string;
  vmid: number | null;
}

export interface External {
  rules: ExternalRule[];
  routes: ExternalRoute[];
}

export interface Overview {
  nodes: Node[];
  guests: GuestRow[];
  storages: Storage[];
  alerts: Alert[];
  external: External | null;
  at: number;
}

export interface GuestPage {
  guest: Guest;
  detail: { ip: string | null; os: string; storage: string | null; onboot: boolean };
  storages: Storage[];
  can: { power: boolean; console: boolean };
}

export interface Sample {
  time: number;
  cpu: number | null;
  mem: number | null;
  net_in: number | null;
  net_out: number | null;
}

export interface TaskStatus {
  running: boolean;
  ok: boolean | null;
  message: string | null;
}

export interface ConsoleGrant {
  id: string;
  type: 'term' | 'vnc';
  password: string | null;
}

export interface Me {
  userid: string;
  csrf: string;
  language: string | null;
  /** `root`: a conta é `root@pam`, a única que mexe no próprio servidor. */
  capabilities: { admin: boolean; root: boolean; /** Pode ver as versões novas do painel. */ updates: boolean };
}

export interface Realm {
  id: string;
  comment: string | null;
  default: boolean;
}

/** Tarefa recente de um nó, como o Proxmox a lista. */
export interface TaskEntry {
  id: string;
  /** Tipo do Proxmox, como `vzdump` ou `qmstart`. */
  type: string;
  /** Em geral o número da máquina. */
  target: string | null;
  user: string;
  /** Segundos. */
  start: number;
  end: number | null;
  running: boolean;
  ok: boolean | null;
  message: string | null;
}

/** Linha do registro de uma tarefa; `n` conta a partir de 1. */
export interface LogLine {
  n: number;
  t: string;
}
