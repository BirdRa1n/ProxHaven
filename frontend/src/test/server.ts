import { vi } from 'vitest';

type Handler = (body: unknown) => { status?: number; body?: unknown };

/** Simula a API do painel. As chaves são `GET /api/...`. */
export function mockApi(routes: Record<string, Handler>) {
  const calls: { key: string; body: unknown; headers: Headers }[] = [];
  vi.stubGlobal('fetch', async (path: string, init: RequestInit = {}) => {
    const key = `${init.method ?? 'GET'} ${path}`;
    const body = init.body ? JSON.parse(String(init.body)) : undefined;
    calls.push({ key, body, headers: new Headers(init.headers) });
    const reply = routes[key]?.(body) ?? { status: 404, body: { code: 'not_found' } };
    const status = reply.status ?? 200;
    return new Response(status === 204 ? null : JSON.stringify(reply.body ?? null), { status });
  });
  return calls;
}

/** Canal ao vivo controlado pelo teste. */
export class FakeEvents extends EventTarget {
  static last: FakeEvents;
  static CLOSED = 2;
  readyState = 1;
  constructor(public url: string) {
    super();
    FakeEvents.last = this;
  }
  close() {
    this.readyState = 2;
  }
  emit(type: string, data: unknown) {
    this.dispatchEvent(new MessageEvent(type, { data: JSON.stringify(data) }));
  }
}

export const ME = { userid: 'admin@pve', csrf: 'token', language: null, capabilities: { admin: true } };
