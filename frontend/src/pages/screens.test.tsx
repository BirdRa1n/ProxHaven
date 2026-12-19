import { act, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { FakeEvents } from '../test/server';
import { guestPage, guestRow, overview } from '../test/data';
import { openApp } from '../test/render';

test('home shows server, machines and access', async () => {
  await openApp('/');
  await screen.findByRole('heading', { level: 1, name: /, admin$/ });
  expect(screen.getByText('Servidor pve no ar há 19 dias · Proxmox VE 9.3.1')).toBeTruthy();
  const row = within(await screen.findByRole('region', { name: 'Máquinas' })).getByRole('row', { name: /web-demo/ });
  expect(row.textContent).toContain('15,4%');
  expect(row.textContent).toContain('1 rota na Cloudflare');
  expect(row.textContent).toContain('Porta 8080');
  expect(row.textContent).not.toContain('9090');
});

test('stale_banner', async () => {
  await openApp('/');
  act(() => FakeEvents.last!.emit('stale', { since: new Date(2026, 0, 1, 10, 30).getTime() }));
  expect(await screen.findByText(/não está respondendo. Dados de 10:30/)).toBeTruthy();
  expect(screen.getByRole('heading', { level: 1, name: /, admin$/ })).toBeTruthy();
  act(() => FakeEvents.last!.emit('overview', overview()));
  await waitFor(() => expect(screen.queryByText(/não está respondendo/)).toBeNull());
});

test('hides_external_card', async () => {
  await openApp('/', { data: overview({ external: null }) });
  await screen.findByRole('region', { name: 'Máquinas' });
  expect(screen.queryByRole('region', { name: 'Acesso externo' })).toBeNull();
  expect(screen.queryByRole('columnheader', { name: 'Acesso' })).toBeNull();
});

test('html_in_name_is_text', async () => {
  const name = '<img src=x>';
  await openApp('/', { data: overview({ guests: [guestRow({ name })] }) });
  expect((await screen.findAllByText(name)).length).toBeGreaterThan(0);
  expect(document.querySelector('img[src="x"]')).toBeNull();
});

test('account without server metrics sees no fake zeros', async () => {
  const [node] = overview().nodes;
  await openApp('/', { data: overview({ nodes: [{ ...node!, cpu: 0, threads: 0, mem: 0, mem_max: 0 }] }) });
  expect(await screen.findByText('Sua conta não pode ver o consumo do servidor.')).toBeTruthy();
  expect(screen.queryByText('0%')).toBeNull();
});

test('alerts name the machine and link to it', async () => {
  const guest = { node: 'pve', kind: 'lxc' as const, vmid: 201 };
  await openApp('/', {
    data: overview({
      alerts: [
        { code: 'guest.disk_high', subject: 'web-demo', value: 0.81, guest },
        { code: 'migration.issues', subject: 'WG Manager', value: 6, guest: null },
      ],
    }),
  });
  const card = within(await screen.findByRole('region', { name: 'Avisos' }));
  expect(card.getByRole('link', { name: 'web-demo quase sem disco' }).getAttribute('href')).toBe('/machines/pve/lxc/201');
  expect(card.getByText('81% ocupado')).toBeTruthy();
  expect(card.getByRole('link', { name: '6 divergências na migração' }).getAttribute('href')).toBe('/network/takeover');
});

test('many ports are summarized in the table', async () => {
  const [rule] = overview().external!.rules;
  const rules = [1001, 1002, 1003, 1004].map((port) => ({ ...rule!, port }));
  await openApp('/machines', { data: overview({ external: { rules, routes: [] } }) });
  expect((await screen.findByRole('row', { name: /web-demo/ })).textContent).toContain('4 portas');
});

test('routes become links only when they are web addresses', async () => {
  const [route] = overview().external!.routes;
  const routes = ['app.example.com', 'javascript:alert(1)'].map((url) => ({ ...route!, url }));
  await openApp('/machines/pve/lxc/201', { data: overview({ external: { rules: [], routes } }) });
  expect((await screen.findByRole('link', { name: 'app.example.com' })).getAttribute('href')).toBe('https://app.example.com');
  expect(screen.getByText('javascript:alert(1)').closest('a')).toBeNull();
});

test('machine page shows address, configuration and exposure', async () => {
  await openApp('/machines/pve/lxc/201');
  await screen.findByRole('heading', { level: 1, name: 'web-demo' });
  const address = within(screen.getByRole('region', { name: 'Endereço' }));
  expect(address.getByText('10.0.0.21')).toBeTruthy();
  expect(address.getByText('https://app.example.com')).toBeTruthy();
  expect(address.getByText('Porta 8080')).toBeTruthy();
  expect(within(screen.getByRole('region', { name: 'Configuração' })).getByText('2 núcleos')).toBeTruthy();
});

test('live data updates the open machine', async () => {
  await openApp('/machines/pve/lxc/201');
  await screen.findByRole('heading', { level: 1, name: 'web-demo' });
  act(() => FakeEvents.last!.emit('overview', overview({ guests: [guestRow({ cpu: 0.9 })] })));
  expect((await screen.findAllByText('90%')).length).toBeGreaterThan(0);
});

test('address that arrives later is shown', async () => {
  const page = guestPage();
  await openApp('/machines/pve/lxc/201', {
    data: overview({ guests: [guestRow({ ip: null })] }),
    page: { ...page, detail: { ...page.detail, ip: null } },
  });
  expect(await screen.findByText('Sem IP')).toBeTruthy();
  act(() => FakeEvents.last!.emit('overview', overview()));
  expect(await screen.findByText('10.0.0.21')).toBeTruthy();
});

test('unknown disk usage is not shown as zero', async () => {
  await openApp('/machines/pve/lxc/201', { data: overview({ guests: [guestRow({ disk: null })] }) });
  await screen.findByRole('heading', { level: 1, name: 'web-demo' });
  expect(await screen.findByText('O Proxmox não informa')).toBeTruthy();
});

test('removed_guest_message', async () => {
  await openApp('/machines/pve/lxc/201', {
    routes: { 'GET /api/guests/pve/lxc/201': () => ({ status: 404, body: { code: 'guest.not_found' } }) },
  });
  expect(await screen.findByText('Esta máquina não existe mais no Proxmox.')).toBeTruthy();
  expect(screen.getByRole('link', { name: 'Voltar para as máquinas' }).getAttribute('href')).toBe('/machines');
});

test('a machine removed while open is explained', async () => {
  await openApp('/machines/pve/lxc/201');
  await screen.findByRole('heading', { level: 1, name: 'web-demo' });
  act(() => FakeEvents.last!.emit('overview', overview({ guests: [] })));
  expect(await screen.findByText('Esta máquina não existe mais no Proxmox.')).toBeTruthy();
});
