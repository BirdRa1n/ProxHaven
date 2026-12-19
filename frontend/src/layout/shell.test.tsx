import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, test } from 'vitest';
import { guestRow, overview, SAMPLES } from '../test/data';
import { openApp } from '../test/render';

test('ctrl k finds a machine and opens it', async () => {
  await openApp('/', { data: overview({ guests: [guestRow({ vmid: 201, name: 'web-demo' }), guestRow({ vmid: 202, name: 'db-demo', running: false })] }) });
  await screen.findByRole('heading', { level: 1 });
  await userEvent.keyboard('{Control>}k{/Control}');
  const box = await screen.findByRole('combobox', { name: 'Buscar' });
  expect(document.activeElement).toBe(box);
  await userEvent.type(box, 'db');
  const list = screen.getByRole('listbox', { name: 'Buscar' });
  const options = within(list).getAllByRole('option');
  expect(options.map((o) => o.textContent)).toEqual([expect.stringContaining('db-demo')]);
  expect(options[0]!.getAttribute('aria-selected')).toBe('true');
  await userEvent.keyboard('{Enter}');
  await waitFor(() => expect(location.pathname).toBe('/machines/pve/lxc/202'));
  expect(screen.queryByRole('combobox', { name: 'Buscar' })).toBeNull();
});

test('search says when nothing matches and lists network screens only to admins', async () => {
  await openApp('/');
  await userEvent.click(await screen.findByRole('button', { name: /Buscar máquinas e telas/ }));
  const box = await screen.findByRole('combobox', { name: 'Buscar' });
  await userEvent.type(box, 'portas');
  expect(within(screen.getByRole('listbox')).getByRole('option', { name: /Rede · Portas/ })).toBeTruthy();
  await userEvent.clear(box);
  await userEvent.type(box, 'zzz');
  expect(screen.getByText('Nada encontrado para “zzz”.')).toBeTruthy();
});

test('bell lists the alerts and closes with escape', async () => {
  const guest = { node: 'pve', kind: 'lxc' as const, vmid: 201 };
  await openApp('/', { data: overview({ alerts: [{ code: 'guest.disk_high', subject: 'web-demo', value: 0.81, guest }] }) });
  const bell = await screen.findByRole('button', { name: 'Avisos, 1 novo' });
  expect(bell.getAttribute('aria-expanded')).toBe('false');
  await userEvent.click(bell);
  expect(bell.getAttribute('aria-expanded')).toBe('true');
  const panel = document.getElementById(bell.getAttribute('aria-controls')!)!;
  expect(within(panel).getByRole('link', { name: /web-demo quase sem disco/ }).getAttribute('href')).toBe('/machines/pve/lxc/201');
  await userEvent.keyboard('{Escape}');
  expect(bell.getAttribute('aria-expanded')).toBe('false');
  expect(document.activeElement).toBe(bell);
});

test('chart period asks the server for that range', async () => {
  const calls = await openApp('/', { routes: { 'GET /api/guests/pve/lxc/201/history?range=week': () => ({ body: SAMPLES }) } });
  const period = await screen.findByRole('group', { name: 'Período' });
  await userEvent.click(within(period).getByRole('button', { name: '7 dias' }));
  expect(within(period).getByRole('button', { name: '7 dias' }).getAttribute('aria-pressed')).toBe('true');
  await waitFor(() => expect(calls.some((c) => c.key === 'GET /api/guests/pve/lxc/201/history?range=week')).toBe(true));
  expect(await screen.findByRole('slider', { name: 'Processador por máquina, Últimos 7 dias' })).toBeTruthy();
  expect(screen.getByText('há 7 dias')).toBeTruthy();
});

test('sidebar collapses and remembers it', async () => {
  await openApp('/');
  await userEvent.click(await screen.findByRole('button', { name: 'Recolher menu' }));
  expect(document.querySelector('.app')!.classList.contains('collapsed')).toBe(true);
  expect(localStorage.getItem('proxhaven.sidebar')).toBe('1');
  await userEvent.click(screen.getByRole('button', { name: 'Expandir menu' }));
  expect(localStorage.getItem('proxhaven.sidebar')).toBe('0');
});
