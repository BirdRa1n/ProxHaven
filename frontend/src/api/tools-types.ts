/** `host` é o próprio servidor; número é um container. */
export type Place = 'host' | number;

export type EntryKind = 'folder' | 'file' | 'link' | 'other';

export interface Entry {
  name: string;
  kind: EntryKind;
  /** Pasta, ou atalho para uma. */
  folder: boolean;
  size: number;
  /** Segundos desde 1970. */
  modified: number;
  mode: number;
  owner: string;
  group: string;
  target: string | null;
}

export interface Folder {
  type: 'folder';
  path: string;
  entries: Entry[];
  truncated: boolean;
  read_only: boolean;
  free: number;
  total: number;
}

export interface TextFile {
  type: 'text';
  path: string;
  text: string;
  version: string;
  mode: number;
  read_only: boolean;
}

export interface TrashEntry {
  id: string;
  path: string;
  at: number;
  /** Versão anterior de um arquivo salvo, e não algo apagado. */
  previous: boolean;
  kind: EntryKind;
  size: number;
}

/** Operações sem conteúdo. */
export type FileOp =
  | { op: 'list'; path: string }
  | { op: 'read'; path: string }
  | { op: 'cancel_upload'; dir: string; upload: string }
  | { op: 'create_folder'; path: string }
  | { op: 'move'; from: string; to: string }
  | { op: 'permissions'; path: string; mode: number }
  | { op: 'trash'; path: string }
  | { op: 'trash_list'; path: string }
  | { op: 'restore'; path: string; id: string }
  | { op: 'purge'; path: string; id: string | null };

export interface UploadPart {
  dir: string;
  name: string;
  /** 32 dígitos hexadecimais, iguais em todas as partes. */
  upload: string;
  offset: number;
  size: number;
  replace: boolean;
}

export interface DockerContainer {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  health: string | null;
  ports: string;
  networks: string;
  project: string | null;
}

export interface DockerImage {
  id: string;
  name: string | null;
  size: string;
  created: string;
  used_by: number;
}

export interface DockerDisk {
  kind: string;
  size: string;
  reclaimable: string;
}

export interface DockerOverview {
  version: string;
  containers: DockerContainer[];
  images: DockerImage[];
  disk: DockerDisk[];
}

export interface DockerStats {
  id: string;
  cpu: number;
  memory: string;
  memory_percent: number;
  network: string;
  disk: string;
}

export interface Pull {
  image: string;
  running: boolean;
  ok: boolean | null;
  last: string;
}

export type DockerChange =
  | { op: 'start' | 'stop' | 'restart' | 'remove_image'; id: string }
  | { op: 'pull'; image: string }
  | { op: 'prune' };

export interface Usage {
  disks: { path: string; kind: string; used: number; free: number }[];
  interfaces: { name: string; up: boolean; mac: string | null; addresses: string[]; received: number; sent: number }[];
}

export type V4 = { mode: 'off' } | { mode: 'dhcp' } | { mode: 'static'; address: string; gateway: string | null };
export type V6 = V4 | { mode: 'auto' };

export interface HostInterface {
  name: string;
  kind: string;
  ports: string[];
  enabled: boolean;
  /** `null` quando a configuração usa algo que o painel não edita. */
  v4: V4 | null;
  v6: V6 | null;
  up: boolean;
  addresses: string[];
  /** É por ela que o servidor sai para a internet. */
  main: boolean;
}

export interface HostNet {
  revision: string;
  interfaces: HostInterface[];
  /** Segundos desde 1970 em que a mudança em teste volta sozinha. */
  undo_at: number | null;
  trying: string | null;
  pending_elsewhere: boolean;
}

export type HostNetOp =
  | { op: 'show' | 'confirm' | 'undo' }
  | { op: 'apply'; revision: string; name: string; enabled: boolean; v4: V4; v6: V6 };

export interface LoginEntry {
  at: string;
  ip: string;
}
