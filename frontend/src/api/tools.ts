import { ApiError, type Options, request } from './client';
import type {
  DockerChange,
  DockerOverview,
  DockerStats,
  FileOp,
  Folder,
  HostNet,
  HostNetOp,
  Place,
  Pull,
  TextFile,
  TrashEntry,
  UploadPart,
  Usage,
} from './tools-types';

const files = <T>(place: Place, op: FileOp) => request<T>('POST', `/files/${place}`, { body: op });
const docker = <T>(vmid: number, op: object, options?: Options) =>
  request<T>('POST', `/docker/${vmid}`, { ...options, body: op });

/** Cabeçalhos só levam ASCII; nomes com acento vão escapados. */
const ascii = (value: unknown) =>
  JSON.stringify(value).replace(/[\u007f-\uffff]/g, (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}`);

/** Salvar e enviar: a operação vai no cabeçalho e o conteúdo, como está, no corpo. */
const content = <T>(place: Place, op: object, raw: Blob | string) =>
  request<T>('PUT', `/files/${place}/content`, { raw, headers: { 'x-proxhaven-op': ascii(op) } });

export const tools = {
  list: (place: Place, path: string) => files<Folder>(place, { op: 'list', path }),
  read: (place: Place, path: string) => files<TextFile>(place, { op: 'read', path }),
  trashList: (place: Place, path: string) => files<{ entries: TrashEntry[] }>(place, { op: 'trash_list', path }),
  change: (place: Place, op: FileOp) => files<unknown>(place, op),
  /** Sem `version`, o arquivo não pode existir ainda. */
  write: (place: Place, path: string, version: string | null, text: string) =>
    content<{ version: string }>(place, { op: 'write', path, version }, text),
  upload: (place: Place, part: UploadPart, bytes: Blob) =>
    content<{ received: number; done: boolean }>(place, { op: 'upload', ...part }, bytes),
  async download(place: Place, path: string) {
    const { id } = await request<{ id: string }>('POST', `/files/${place}/download`, { body: { path } });
    const link = document.createElement('a');
    link.href = `/api/download/${encodeURIComponent(id)}`;
    // Assim uma recusa aparece como download que falhou, sem tirar ninguém da tela.
    link.download = '';
    link.click();
  },
  usage: (place: Place, options?: Options) => request<Usage>('GET', `/usage/${place}`, options),
  docker: (vmid: number, options?: Options) => docker<DockerOverview>(vmid, { op: 'show' }, options),
  dockerStats: async (vmid: number, options?: Options) =>
    (await docker<{ containers: DockerStats[] }>(vmid, { op: 'stats' }, options)).containers,
  dockerLogs: async (vmid: number, id: string) => (await docker<{ text: string }>(vmid, { op: 'logs', id })).text,
  dockerPull: async (vmid: number, options?: Options) =>
    (await docker<{ pull: Pull | null }>(vmid, { op: 'progress' }, options)).pull,
  dockerChange: (vmid: number, op: DockerChange) => docker<{ freed?: string }>(vmid, op),
  hostNet: (op: HostNetOp, options?: Options) => request<HostNet>('POST', '/host-network', { ...options, body: op }),
};

export const isCode = (error: unknown, code: string) => error instanceof ApiError && error.code === code;
