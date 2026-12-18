import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, test, vi } from 'vitest';
import { guestPage, guestRow, overview } from '../test/data';
import { openApp } from '../test/render';

const PATH = '/machines/pve/lxc/201';
const POWER = 'POST /api/guests/pve/lxc/201/power';
const TASK = 'GET /api/tasks/UPID%3A1';
const stopped = overview({ guests: [guestRow({ running: false })] });
const started = () => ({ body: { task: 'UPID:1' } });

const button = (name: string) => screen.findByRole('button', { name });

test('confirm_names_the_guest', async () => {
  const calls = await openApp(PATH, {
    routes: { [POWER]: started, [TASK]: () => ({ body: { running: false, ok: true, message: null } }) },
  });
  for (const [name, title] of [
    ['Desligar', 'Desligar web-demo?'],
    ['Reiniciar', 'Reiniciar web-demo?'],
    ['Forçar parada', 'Forçar a parada de web-demo?'],
  ] as const) {
    await userEvent.click(await button(name));
    const dialog = within(await screen.findByRole('alertdialog', { name: title }));
    await userEvent.click(dialog.getByRole('button', { name: 'Cancelar' }));
    expect(screen.queryByRole('alertdialog')).toBeNull();
  }
  expect(calls.some((c) => c.key === POWER)).toBe(false);

  await userEvent.click(await button('Desligar'));
  await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Desligar' }));
  expect(await screen.findByText('Máquina desligada')).toBeTruthy();
  expect(calls.find((c) => c.key === POWER)?.body).toEqual({ action: 'shutdown' });
});

test('starting needs no confirmation', async () => {
  const calls = await openApp(PATH, {
    data: stopped,
    routes: { [POWER]: started, [TASK]: () => ({ body: { running: true, ok: null, message: null } }) },
  });
  expect(screen.queryByRole('button', { name: 'Desligar' })).toBeNull();
  await userEvent.click(await button('Ligar'));
  expect(await screen.findByText('Ligando')).toBeTruthy();
  expect(calls.find((c) => c.key === POWER)?.body).toEqual({ action: 'start' });
  expect(((await button('Ligar')) as HTMLButtonElement).disabled).toBe(true);
});

test('force_stop_warns', async () => {
  await openApp(PATH);
  await userEvent.click(await button('Forçar parada'));
  expect((await screen.findByRole('alertdialog')).textContent).toContain('dados que não foram salvos podem ser perdidos');
});

test('a stuck shutdown can still be forced', async () => {
  await openApp(PATH, {
    routes: { [POWER]: started, [TASK]: () => ({ body: { running: true, ok: null, message: null } }) },
  });
  await userEvent.click(await button('Desligar'));
  await userEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Desligar' }));
  await screen.findByText('Desligando');
  expect(((await button('Reiniciar')) as HTMLButtonElement).disabled).toBe(true);
  expect(((await button('Forçar parada')) as HTMLButtonElement).disabled).toBe(false);
});

test('buttons_follow_permissions', async () => {
  await openApp(PATH, { page: guestPage({ can: { power: false, console: false } }) });
  await screen.findByRole('heading', { level: 1, name: 'web-demo' });
  for (const name of ['Ligar', 'Desligar', 'Reiniciar', 'Forçar parada']) {
    expect(screen.queryByRole('button', { name })).toBeNull();
  }
  expect(screen.queryByRole('link', { name: 'Abrir console' })).toBeNull();
});

test('console is offered only for running machines', async () => {
  await openApp(PATH, { data: stopped });
  await button('Ligar');
  expect(screen.queryByRole('link', { name: 'Abrir console' })).toBeNull();
});

test('task_failure_shows_detail', async () => {
  await openApp(PATH, {
    data: stopped,
    routes: { [POWER]: started, [TASK]: () => ({ body: { running: false, ok: false, message: 'startup failed' } }) },
  });
  await userEvent.click(await button('Ligar'));
  const alert = await screen.findByRole('alert');
  expect(alert.textContent).toContain('Não foi possível ligar');
  expect(alert.textContent).toContain('O Proxmox recusou a operação.');
  expect(within(alert).getByText('startup failed')).toBeTruthy();
});

test('refused action is explained', async () => {
  await openApp(PATH, { data: stopped, routes: { [POWER]: () => ({ status: 409, body: { code: 'task.busy' } }) } });
  await userEvent.click(await button('Ligar'));
  expect((await screen.findByRole('alert')).textContent).toContain('Já há uma ação em andamento');
});

const opened = vi.hoisted(() => ({ last: null as null | { url: string; onOpen: () => void; onClose: () => void }, count: 0 }));
vi.mock('../console/term', () => ({
  open: (_target: HTMLElement, options: NonNullable<typeof opened.last>) => {
    opened.last = options;
    opened.count += 1;
    return { close() {} };
  },
}));

test('lost console offers to reconnect', async () => {
  let id = 0;
  const calls = await openApp(`${PATH}/console`, {
    routes: {
      'POST /api/guests/pve/lxc/201/console': () => ({ body: { id: `grant${++id}`, type: 'term', password: null } }),
    },
  });
  await waitFor(() => expect(opened.last?.url).toMatch(/\/api\/console\/grant1$/));
  act(() => opened.last!.onOpen());
  expect(await screen.findByText('Conectado')).toBeTruthy();
  act(() => opened.last!.onClose());
  expect(await screen.findByText('Conexão encerrada')).toBeTruthy();
  await userEvent.click(await button('Reconectar'));
  await waitFor(() => expect(opened.last?.url).toMatch(/grant2$/));
  expect(calls.filter((c) => c.key.endsWith('/console')).length).toBe(2);
});
