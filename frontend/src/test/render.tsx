import { act, render, screen } from '@testing-library/react';
import type { GuestPage, Overview } from '../api/types';
import { App } from '../App';
import { guestPage, overview, SAMPLES } from './data';
import { FakeEvents, ME, mockApi } from './server';

type Routes = Parameters<typeof mockApi>[0];

/** Abre o painel já autenticado em `path`, com o primeiro conjunto de dados ao vivo. */
export async function openApp(path: string, { data = overview(), page = guestPage(), routes = {} }: { data?: Overview; page?: GuestPage; routes?: Routes } = {}) {
  FakeEvents.install();
  history.replaceState(null, '', path);
  const calls = mockApi({
    'GET /api/auth/me': () => ({ body: ME }),
    'GET /api/nodes/pve/history': () => ({ body: SAMPLES }),
    'GET /api/guests/pve/lxc/201': () => ({ body: page }),
    'GET /api/guests/pve/lxc/201/history': () => ({ body: SAMPLES }),
    ...routes,
  });
  render(<App />);
  await screen.findByRole('navigation');
  const events = await FakeEvents.opened();
  act(() => events.emit('overview', data));
  return calls;
}
