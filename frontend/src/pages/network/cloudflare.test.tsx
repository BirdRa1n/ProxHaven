import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, test } from 'vitest';
import type { Alert } from '../../api/types';
import { forward, network, overview, route, tunnel, vps } from '../../test/data';
import { networkRoutes, openApp, opsOf } from '../../test/render';
import { ME } from '../../test/server';

const click = async (name: string | RegExp, role = 'button') => userEvent.click(await screen.findByRole(role, { name }));
const inDialog = () => within(document.querySelector('dialog[open]') as HTMLElement);
const open = (view = network(), change?: Parameters<typeof networkRoutes>[1]) =>
  openApp('/network/cloudflare', { routes: networkRoutes(view, change) });

test('token says what is missing and how to fix it', async () => {
  await open(network({ accounts: [{ id: 1, name: 'conta-demo', missing: ['dns'] }, { id: 2, name: 'nova', missing: null }] }));
  expect(await screen.findByText(/Zona > DNS > Editar/)).toBeTruthy();
  expect(screen.queryByText(/Conta > Cloudflare Tunnel > Editar/)).toBeNull();
  expect(screen.getByText('Ainda não conferido')).toBeTruthy();
});

test('route created outside needs an extra confirmation to be removed', async () => {
  const calls = await open(network({ tunnels: [tunnel({ routes: [route({ outside: true })] })] }));
  expect(await screen.findByText('Criado fora do painel')).toBeTruthy();
  await click('Remover app.example.com');
  const confirm = inDialog().getByRole('button', { name: 'Remover' }) as HTMLButtonElement;
  expect(confirm.disabled).toBe(true);
  await userEvent.click(inDialog().getByRole('checkbox'));
  await userEvent.click(confirm);
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'remove_route', tunnel: 3, host: 'app.example.com' }));
});

test('route from the panel is removed with one confirmation', async () => {
  await open();
  await click('Remover app.example.com');
  expect(inDialog().queryByRole('checkbox')).toBeNull();
  expect((inDialog().getByRole('button', { name: 'Remover' }) as HTMLButtonElement).disabled).toBe(false);
});

test('DNS elsewhere shows where it points before replacing', async () => {
  const calls = await open(network(), (op) =>
    op.op === 'save_route' && !op.route.replace_dns
      ? { status: 409, body: { code: 'network.dns_elsewhere', detail: 'antigo.example.net' } }
      : { body: { reply: 'view', view: network() } },
  );
  await click('Adicionar endereço');
  await userEvent.type(screen.getByLabelText('Endereço público'), 'novo.example.com');
  await userEvent.type(screen.getByLabelText('Porta do programa'), '3000');
  await userEvent.click(inDialog().getByRole('button', { name: 'Salvar' }));
  expect(await screen.findByText(/hoje aponta para antigo\.example\.net/)).toBeTruthy();
  expect((screen.getByLabelText('Endereço público') as HTMLInputElement).value).toBe('novo.example.com');
  expect(opsOf(calls).length).toBe(1);
  await userEvent.click(inDialog().getByRole('button', { name: 'Trocar o DNS e salvar' }));
  await waitFor(() => expect(opsOf(calls).length).toBe(2));
  expect(opsOf(calls)[1]!.op).toEqual({
    op: 'save_route',
    route: { tunnel: 3, host: 'novo.example.com', service: { scheme: 'http', host: 'localhost', port: 3000 }, replace_dns: true },
  });
});

test('permission to replace the DNS is not kept for another address', async () => {
  const calls = await open(network(), () => ({ status: 409, body: { code: 'network.dns_elsewhere', detail: 'antigo.example.net' } }));
  await click('Adicionar endereço');
  await userEvent.type(screen.getByLabelText('Endereço público'), 'a.example.com');
  await userEvent.type(screen.getByLabelText('Porta do programa'), '3000');
  await userEvent.click(inDialog().getByRole('button', { name: 'Salvar' }));
  await screen.findByText(/hoje aponta para/);
  await userEvent.type(screen.getByLabelText('Endereço público'), '.br');
  expect(screen.queryByText(/hoje aponta para/)).toBeNull();
  await userEvent.click(inDialog().getByRole('button', { name: 'Salvar' }));
  await waitFor(() => expect(opsOf(calls)[1]?.op).toMatchObject({ route: { replace_dns: false } }));
});

test('a route with DNS elsewhere says where and asks before fixing', async () => {
  const calls = await open(network({ tunnels: [tunnel({ routes: [route({ dns: { state: 'elsewhere', to: '198.51.100.1' } })] })] }));
  expect(await screen.findByText(/aponta para 198\.51\.100\.1/)).toBeTruthy();
  await click('Corrigir o DNS de app.example.com');
  expect(opsOf(calls)).toEqual([]);
  expect((await screen.findByRole('alertdialog')).textContent).toContain('198.51.100.1');
  await userEvent.click(inDialog().getByRole('button', { name: 'Trocar o DNS' }));
  await waitFor(() => expect(opsOf(calls)[0]?.op).toMatchObject({ op: 'save_route', route: { host: 'app.example.com', replace_dns: true } }));
});

test('a missing DNS record can be created again without a confirmation', async () => {
  const calls = await open(network({ tunnels: [tunnel({ routes: [route({ dns: { state: 'missing' } })] })] }));
  await click('Corrigir o DNS de app.example.com');
  await waitFor(() => expect(opsOf(calls)[0]?.op).toMatchObject({ op: 'save_route', route: { replace_dns: false } }));
});

test('repeated and unknown routes are explained and not editable', async () => {
  const routes = [route(), route({ shadowed: true }), route({ host: 'x.example.com', service: 'unix:/run/x', editable: null })];
  await open(network({ tunnels: [tunnel({ routes })] }));
  expect(await screen.findByText(/nunca é usado/)).toBeTruthy();
  expect(screen.getAllByRole('button', { name: 'Editar app.example.com' }).length).toBe(1);
  expect(screen.getByText(/não sabe editar este tipo/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'Editar x.example.com' })).toBeNull();
});

test('a tunnel found outside can be associated with a machine', async () => {
  const calls = await open(network({ tunnels: [tunnel({ id: null, place: { kind: 'unknown' }, state: 'down' })] }));
  expect(await screen.findByText('Parado')).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'Adicionar endereço' })).toBeNull();
  await click('Dizer onde ele roda');
  await userEvent.selectOptions(screen.getByLabelText('Máquina'), 'Servidor Proxmox');
  await userEvent.click(inDialog().getByRole('button', { name: 'Salvar' }));
  await waitFor(() =>
    expect(opsOf(calls)[0]?.op).toEqual({ op: 'adopt_tunnel', account: 1, tunnel: tunnel().tunnel, place: { kind: 'host' } }),
  );
});

test('a token without access to tunnels says which permission is missing', async () => {
  await open(network(), () => ({ status: 503, body: { code: 'network.cloudflare_denied', detail: 'tunnels' } }));
  await click('Adicionar conta');
  await userEvent.type(screen.getByLabelText('Nome da conta'), 'casa');
  await userEvent.type(screen.getByLabelText('ID da conta'), 'abc');
  await userEvent.type(screen.getByLabelText('Token da API'), 'token-ficticio');
  await userEvent.click(inDialog().getByRole('button', { name: 'Adicionar' }));
  expect((await screen.findByRole('alert')).textContent).toContain('Conta > Cloudflare Tunnel > Editar');
});

test.each([
  ['running', /cloudflared ainda está rodando/],
  ['routes', /ainda tem endereços/],
])('a tunnel in use (%s) says what to do first', async (detail, text) => {
  await open(network({ tunnels: [tunnel({ routes: [] })] }), () => ({ status: 409, body: { code: 'network.tunnel_in_use', detail } }));
  await click('Remover túnel tunel-web');
  await userEvent.click(inDialog().getByRole('button', { name: 'Remover túnel' }));
  expect((await inDialog().findByRole('alert')).textContent).toMatch(text);
});

test('a cloudflared task refused for another tunnel asks before replacing', async () => {
  const calls = await open(network({ tunnels: [tunnel({ state: 'inactive' })] }), (op) => {
    if (op.op === 'show_task') return { status: 409, body: { code: 'network.other_tunnel', detail: 'tunel-antigo' } };
    return { body: { reply: 'task', task: { id: 't', vmid: 201, state: op.op === 'run_guest_task' && op.task.task === 'install_cloudflared' && op.task.replace ? 'done' : 'running', log: [] } } };
  });
  await click('Instalar em web-demo');
  const box = await screen.findByRole('alertdialog', {}, { timeout: 4000 });
  expect(box.textContent).toContain('tunel-antigo');
  await userEvent.click(within(box).getByRole('button', { name: 'Substituir' }));
  await waitFor(() => expect(opsOf(calls).at(-1)?.op).toMatchObject({ op: 'run_guest_task', task: { replace: true } }));
});

test('a task refused because the machine stopped is explained', async () => {
  await open(network({ tunnels: [tunnel({ state: 'inactive' })] }), (op) =>
    op.op === 'show_task'
      ? { status: 409, body: { code: 'network.guest_stopped' } }
      : { body: { reply: 'task', task: { id: 't', vmid: 201, state: 'running', log: [] } } },
  );
  await click('Instalar em web-demo');
  expect((await screen.findByRole('alert', {}, { timeout: 4000 })).textContent).toContain('A máquina está desligada');
});

test('a tunnel with addresses cannot be removed yet', async () => {
  await open();
  expect(((await screen.findByRole('button', { name: 'Remover túnel tunel-web' })) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getByText(/Remova os endereços antes/)).toBeTruthy();
});

test('replacing a cloudflared that uses another tunnel asks first', async () => {
  const calls = await open(network({ tunnels: [tunnel({ state: 'inactive' })] }), (op) =>
    op.op === 'run_guest_task' && op.task.task === 'install_cloudflared' && !op.task.replace
      ? { status: 409, body: { code: 'network.other_tunnel', detail: 'tunel-antigo' } }
      : { body: { reply: 'task', task: { id: 't', vmid: 201, state: 'done', log: [] } } },
  );
  await click('Instalar em web-demo');
  const box = await screen.findByRole('alertdialog');
  expect(box.textContent).toContain('tunel-antigo');
  await userEvent.click(within(box).getByRole('button', { name: 'Substituir' }));
  expect(await screen.findByText('Concluído em web-demo')).toBeTruthy();
  expect(opsOf(calls).map((c) => (c.op as { task: { replace: boolean } }).task.replace)).toEqual([false, true]);
});

const guestNetwork = () => screen.findByRole('region', { name: 'Rede' });
const peer = { ...vps().peers[1]!, key: 'C'.repeat(43) + '=', role: { kind: 'guest' as const, vmid: 201 }, last_seen: Date.now() / 1000 };

test('machine page lists its ports, tunnels and addresses with actions', async () => {
  const view = network({
    vps: [vps({ peers: [...vps().peers, peer] })],
    forwards: [forward(), forward({ id: 16, port: 7070, target: { kind: 'guest', vmid: 202 } })],
  });
  const calls = await openApp('/machines/pve/lxc/201', { routes: networkRoutes(view) });
  const card = within(await guestNetwork());
  expect(await card.findByText(/^8080 TCP/)).toBeTruthy();
  expect(card.queryByText(/7070/)).toBeNull();
  expect(card.getByText('app.example.com')).toBeTruthy();
  expect(card.getByText('tunel-web')).toBeTruthy();
  expect(card.getByText(/vps-demo, 10\.8\.0\.3/)).toBeTruthy();
  await userEvent.click(card.getByRole('button', { name: 'Abrir uma porta' }));
  expect((screen.getByLabelText('Máquina') as HTMLSelectElement).value).toBe('201');
  expect(opsOf(calls)).toEqual([]);
});

test('machine page hides network details from limited accounts', async () => {
  const me = { ...ME, capabilities: { admin: false } };
  const calls = await openApp('/machines/pve/lxc/201', { routes: { 'GET /api/auth/me': () => ({ body: me }) } });
  await screen.findByRole('heading', { level: 1, name: 'web-demo' });
  expect(screen.queryByRole('region', { name: 'Rede' })).toBeNull();
  expect(calls.some((c) => c.key.endsWith('/api/network'))).toBe(false);
});

test('a broken port can be applied again from the machine page', async () => {
  const calls = await openApp('/machines/pve/lxc/201', { routes: networkRoutes(network({ forwards: [forward({ on_vps: 'missing', on_host: 'missing' })] })) });
  await click('Aplicar de novo a porta 8080');
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'reapply', vps: 1 }));
});

test('machine page is read only before the takeover', async () => {
  await openApp('/machines/pve/lxc/201', { routes: networkRoutes(network({ editable: false })) });
  const card = within(await guestNetwork());
  await card.findByText(/^8080 TCP/);
  expect(card.queryAllByRole('button')).toEqual([]);
});

test.each<[Alert['code'], string, string, string]>([
  ['network.rule_missing', '8443/tcp', '/network/ports', 'A porta 8443/tcp não está funcionando'],
  ['network.vps_silent', 'vps-demo', '/network/vps', 'vps-demo não responde'],
  ['network.tunnel_down', 'tunel-web', '/network/cloudflare', 'Túnel tunel-web parado'],
  ['network.address_taken', '8443/tcp', '/network/ports', 'A porta 8443/tcp leva a um endereço que agora é de outra máquina'],
  ['network.address_outside_lan', '8443/tcp', '/network/ports', 'A máquina da porta 8443/tcp mudou para um endereço fora da rede local'],
  ['network.legacy_running', 'WG Manager', '/network/takeover', 'O WG Manager foi ligado de novo'],
  ['migration.issues', 'WG Manager', '/network/takeover', 'na migração'],
])('alert %s says what happened and leads to the right screen', async (code, subject, path, text) => {
  await openApp('/', { data: overview({ alerts: [{ code, subject, value: null, guest: null }] }) });
  const card = within(await screen.findByRole('region', { name: 'Avisos' }));
  const link = card.getByRole('link');
  expect(link.getAttribute('href')).toBe(path);
  expect(link.textContent).toContain(text);
  expect(card.queryByText(/alert\./)).toBeNull();
});

test('an alert this version does not know does not break the dashboard', async () => {
  const alert = { code: 'network.future', subject: 'algo-novo', value: null, guest: null } as unknown as Alert;
  await openApp('/', { data: overview({ alerts: [alert] }) });
  expect(await screen.findByText('algo-novo')).toBeTruthy();
});
