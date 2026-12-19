import type { NetReply, NetworkRequest, NetworkView } from './network-types';
import type { LoginEntry } from './tools-types';
import type {
  ConsoleGrant,
  GuestPage,
  GuestRef,
  Me,
  PowerAction,
  Realm,
  LogLine,
  Sample,
  TaskEntry,
  TaskStatus,
} from './types';

export class ApiError extends Error {
  constructor(
    readonly code: string,
    readonly detail?: string,
  ) {
    super(code);
  }
}

let csrf = '';
let clockSkew = 0;

/** Hora do servidor, em milissegundos. Os prazos da rede são dele, e o relógio daqui pode estar errado. */
export const serverNow = () => Date.now() + clockSkew;

function syncClock(response: Response) {
  const date = Date.parse(response.headers.get('date') ?? '');
  if (Number.isFinite(date)) clockSkew = date - Date.now();
}
let onExpired = () => {};

/** Avisado quando o servidor recusa a sessão, em qualquer chamada. */
export function handleExpired(handler: () => void) {
  onExpired = handler;
}

export interface Options {
  body?: unknown;
  /** Conteúdo enviado como está, no lugar de `body`. */
  raw?: Blob | string;
  headers?: Record<string, string>;
  /** Atualização automática: não prolonga a sessão de quem se afastou. */
  background?: boolean;
}

const refuse = () => Promise.reject(new ApiError('auth.locked'));
let onLocked: () => Promise<void> = refuse;

/** Chamado quando uma área sensível pede senha e código de novo. A promessa termina com a área liberada. */
export function handleLocked(handler: (() => Promise<void>) | null) {
  onLocked = handler ?? refuse;
}

/** Com a área bloqueada, pede a liberação e repete o pedido uma vez. */
export async function request<T>(method: string, path: string, options: Options = {}): Promise<T> {
  try {
    return await send<T>(method, path, options);
  } catch (error) {
    // Uma atualização automática não abre janela no meio do que a pessoa está fazendo.
    if (options.background || !(error instanceof ApiError && error.code === 'auth.locked')) throw error;
    await onLocked();
    return send<T>(method, path, options);
  }
}

async function send<T>(method: string, path: string, { body, raw, headers: extra, background }: Options): Promise<T> {
  const headers: Record<string, string> = { ...extra };
  if (method !== 'GET') headers['x-csrf-token'] = csrf;
  if (body !== undefined) headers['content-type'] = 'application/json';
  if (raw !== undefined) headers['content-type'] = 'application/octet-stream';
  if (background) headers['x-proxhaven-background'] = '1';
  let response: Response;
  try {
    response = await fetch(`/api${path}`, { method, headers, body: raw ?? (body === undefined ? undefined : JSON.stringify(body)) });
  } catch {
    throw new ApiError('offline');
  }
  syncClock(response);
  if (response.ok) return (response.status === 204 ? undefined : await response.json()) as T;
  const problem = (await response.json().catch(() => ({}))) as { code?: string; detail?: string };
  const error = new ApiError(problem.code ?? 'internal', problem.detail);
  if (error.code === 'auth.expired') onExpired();
  throw error;
}

export const guestPath = (g: GuestRef) => `${encodeURIComponent(g.node)}/${g.kind}/${g.vmid}`;

/** Período do histórico: 24 horas, 7 dias ou 30 dias. */
export type Range = 'day' | 'week' | 'month';
const rangeQuery = (range: Range) => (range === 'day' ? '' : `?range=${range}`);

export const api = {
  async me() {
    const me = await request<Me>('GET', '/auth/me');
    csrf = me.csrf;
    return me;
  },
  realms: () => request<Realm[]>('GET', '/auth/realms'),
  login: (username: string, realm: string, password: string) =>
    request<{ totp: boolean }>('POST', '/auth/login', { body: { username, realm, password } }),
  totp: (code: string) => request<{ totp: boolean }>('POST', '/auth/totp', { body: { code } }),
  unlock: (password: string, code: string) => request<void>('POST', '/auth/unlock', { body: { password, code } }),
  logins: () => request<LoginEntry[]>('GET', '/auth/logins'),
  logout: () => request<void>('POST', '/auth/logout'),
  savePrefs: (language: string) => request<void>('PUT', '/prefs', { body: { language } }),
  guest: (g: GuestRef, options?: Options) => request<GuestPage>('GET', `/guests/${guestPath(g)}`, options),
  /** Sem `range`, as últimas 24 horas. */
  guestHistory: (g: GuestRef, range: Range = 'day') =>
    request<Sample[]>('GET', `/guests/${guestPath(g)}/history${rangeQuery(range)}`, { background: true }),
  nodeHistory: (node: string) =>
    request<Sample[]>('GET', `/nodes/${encodeURIComponent(node)}/history`, { background: true }),
  power: (g: GuestRef, action: PowerAction) =>
    request<{ task: string }>('POST', `/guests/${guestPath(g)}/power`, { body: { action } }),
  task: (id: string) => request<TaskStatus>('GET', `/tasks/${encodeURIComponent(id)}`, { background: true }),
  nodeTasks: (node: string) => request<TaskEntry[]>('GET', `/nodes/${encodeURIComponent(node)}/tasks`, { background: true }),
  /** Linhas a partir de `start`, que conta de zero. */
  taskLog: (id: string, start: number) =>
    request<LogLine[]>('GET', `/tasks/${encodeURIComponent(id)}/log?start=${start}`, { background: true }),
  console: (g: GuestRef) => request<ConsoleGrant>('POST', `/guests/${guestPath(g)}/console`),
  nodeConsole: (node: string) => request<ConsoleGrant>('POST', `/nodes/${encodeURIComponent(node)}/console`),
  network: (options?: Options) => request<NetworkView>('GET', '/network', options),
  /** Leituras automáticas, como acompanhar uma tarefa, passam `background` para não estender a sessão. */
  changeNetwork: (body: NetworkRequest, { background = false } = {}) =>
    request<NetReply>('POST', '/network', { body, background }),
};
