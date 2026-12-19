import { vi } from 'vitest';

type Reply = { status?: number; body?: unknown; headers?: Record<string, string> };
export type Handler = (body: unknown) => Reply | Promise<Reply>;

/** Simula a API do painel. As chaves são `GET /api/...`. */
export function mockApi(routes: Record<string, Handler>) {
  const calls: { key: string; body: unknown; headers: Headers }[] = [];
  vi.stubGlobal('fetch', async (path: string, init: RequestInit = {}) => {
    const key = `${init.method ?? 'GET'} ${path}`;
    const headers = new Headers(init.headers);
    const op = headers.get('x-proxhaven-op');
    // No envio de conteúdo, o teste vê a operação e o conteúdo juntos.
    const body = op ? { ...JSON.parse(op), content: init.body } : init.body ? JSON.parse(String(init.body)) : undefined;
    calls.push({ key, body, headers });
    const reply = (await routes[key]?.(body)) ?? { status: 404, body: { code: 'not_found' } };
    const status = reply.status ?? 200;
    return new Response(status === 204 ? null : JSON.stringify(reply.body ?? null), { status, headers: { date: new Date().toUTCString(), ...reply.headers } });
  });
  return calls;
}

/** Canal ao vivo controlado pelo teste. */
export class FakeEvents extends EventTarget {
  static last: FakeEvents | undefined;
  static CLOSED = 2;
  readyState = 1;
  constructor(public url: string) {
    super();
    FakeEvents.last = this;
  }
  close() {
    this.readyState = 2;
  }
  /** O canal é aberto logo depois de a tela aparecer, e não junto com ela. */
  static async opened() {
    return vi.waitFor(() => {
      if (!FakeEvents.last) throw new Error('canal ao vivo ainda não aberto');
      return FakeEvents.last;
    });
  }
  static install() {
    FakeEvents.last = undefined;
    vi.stubGlobal('EventSource', FakeEvents);
  }
  emit(type: string, data: unknown) {
    this.dispatchEvent(new MessageEvent(type, { data: JSON.stringify(data) }));
  }
}

export const ME = { userid: 'admin@pve', csrf: 'token', language: null, capabilities: { admin: true, root: true, updates: false } };
