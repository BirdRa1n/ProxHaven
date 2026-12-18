import { act, render, screen } from '@testing-library/react';
import type { NetOp, NetworkView } from '../api/network-types';
import type { GuestPage, Overview } from '../api/types';
import { App } from '../App';
import { guestPage, network, overview, SAMPLES } from './data';
import { FakeEvents, ME, mockApi } from './server';

type Routes = Parameters<typeof mockApi>[0];

/** Abre o painel já autenticado em `path`, com o primeiro conjunto de dados ao vivo. */
export async function openApp(path: string, { data = overview(), page = guestPage(), routes = {} }: { data?: Overview; page?: GuestPage; routes?: Routes } = {}) {
  FakeEvents.install();
  history.replaceState(null, '', path);
  const calls = mockApi({
    'GET /api/auth/me': () => ({ body: ME }),
    'GET /api/nodes/pve/history': () => ({ body: SAMPLES }),
    'GET /api/network': () => ({ body: network() }),
    'GET /api/guests/pve/lxc/201': () => ({ body: page }),
    'GET /api/guests/pve/lxc/201/history': () => ({ body: SAMPLES }),
    ...routes,
  });
  render(<App />);
  await screen.findByRole('main');
  const events = await FakeEvents.opened();
  act(() => events.emit('overview', data));
  return calls;
}

export const CHANGE = 'POST /api/network';

/** Responde com a visão; em `POST`, usa a resposta de `change` ou devolve a mesma visão. */
export function networkRoutes(view: NetworkView | (() => NetworkView), change?: (op: NetOp) => { status?: number; body: unknown }): Routes {
  const current = () => (typeof view === 'function' ? view() : view);
  return {
    'GET /api/network': () => ({ body: current() }),
    [CHANGE]: (body) => change?.((body as { op: NetOp }).op) ?? { body: { reply: 'view', view: current() } },
  };
}

/** Pedidos de mudança enviados até agora. */
export const opsOf = (calls: Awaited<ReturnType<typeof openApp>>) =>
  calls.filter((c) => c.key === CHANGE).map((c) => c.body as { revision: number; op: NetOp });
