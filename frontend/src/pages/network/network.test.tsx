import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, test } from 'vitest';
import type { Seen } from '../../api/network-types';
import { DEVICE_KEY, forward, network, takeover, vps } from '../../test/data';
import { networkRoutes, openApp, opsOf } from '../../test/render';
import { ME } from '../../test/server';

const click = async (name: string | RegExp, role = 'button') => userEvent.click(await screen.findByRole(role, { name }));
const ports = (view = network(), change?: Parameters<typeof networkRoutes>[1]) =>
  openApp('/network/ports', { routes: networkRoutes(view, change) });

const anyDialog = () => within((document.querySelector('dialog[open]') ?? document.body) as HTMLElement);

test('network is only for administrators', async () => {
  const me = { ...ME, capabilities: { admin: false } };
  const calls = await openApp('/network/ports', { routes: { 'GET /api/auth/me': () => ({ body: me }) } });
  await screen.findByRole('link', { name: 'Painel' });
  expect(screen.queryByRole('link', { name: 'Rede' })).toBeNull();
  expect(await screen.findByText('Só administradores podem ver e alterar a rede.')).toBeTruthy();
  expect(calls.some((c) => c.key === 'GET /api/network')).toBe(false);
});

test('network menu leads to ports, VPS and Cloudflare', async () => {
  await openApp('/', { routes: networkRoutes(network()) });
  await click('Rede', 'link');
  await screen.findByRole('heading', { level: 1, name: 'Portas' });
  expect(location.pathname).toBe('/network/ports');
  const tabs = within(screen.getByRole('navigation', { name: 'Rede' }));
  expect(tabs.getAllByRole('link').map((a) => a.getAttribute('href'))).toEqual(['/network/ports', '/network/vps', '/network/cloudflare']);
});

test('form suggests machines instead of addresses', async () => {
  const calls = await ports();
  await click('Abrir uma porta');
  const machine = screen.getByLabelText('Máquina') as HTMLSelectElement;
  expect([...machine.options].map((o) => o.text)).toEqual([
    'Escolha uma máquina', 'web-demo', 'db-demo', 'Outro aparelho da rede (informar o IP)',
  ]);
  expect(screen.queryByLabelText('IP do aparelho')).toBeNull();
  await userEvent.selectOptions(machine, 'web-demo');
  await userEvent.type(screen.getByLabelText('Porta na internet'), '8443');
  expect((screen.getByLabelText('Porta na máquina') as HTMLInputElement).value).toBe('8443');
  await userEvent.click(anyDialog().getByRole('button', { name: 'Abrir porta' }));
  await waitFor(() => expect(document.querySelector('dialog')).toBeNull());
  expect(opsOf(calls)).toEqual([
    {
      revision: 7,
      op: {
        op: 'save_forward',
        forward: {
          id: null, vps: 1, port: 8443, protocol: 'tcp', target: { kind: 'guest', vmid: 201 }, target_port: 8443,
          path: null, description: null, enabled: true,
        },
      },
    },
  ]);
});

test('a device without a machine can be reached by address', async () => {
  const calls = await ports();
  await click('Abrir uma porta');
  await userEvent.selectOptions(screen.getByLabelText('Máquina'), 'Outro aparelho da rede (informar o IP)');
  await userEvent.type(screen.getByLabelText('IP do aparelho'), '192.0.2.40');
  await userEvent.type(screen.getByLabelText('Porta na internet'), '9000');
  await userEvent.click(anyDialog().getByRole('button', { name: 'Abrir porta' }));
  await waitFor(() => expect(opsOf(calls)[0]?.op).toMatchObject({ forward: { target: { kind: 'address', ip: '192.0.2.40' } } }));
});

test('no_answer is never shown as active', async () => {
  const states: [Seen, Seen | null][] = [['no_answer', 'active'], ['active', 'no_answer'], ['no_answer', null]];
  await ports(network({ forwards: states.map(([on_vps, on_host], i) => forward({ id: i, port: 8000 + i, on_vps, on_host, reach: 'open' })) }));
  const badges = await screen.findAllByText('Sem resposta');
  expect(badges.length).toBe(3);
  for (const badge of badges) expect(badge.className).not.toMatch(/\bon\b/);
  expect(screen.queryByText('Ativa')).toBeNull();
  expect(screen.queryByText(/respondeu pelo endereço público/i)).toBeNull();
});

test('partial and missing rules say where and offer to apply again', async () => {
  const calls = await ports(network({ forwards: [forward({ on_host: 'missing' })] }));
  expect(await screen.findByText('Incompleta')).toBeTruthy();
  expect(screen.getByText('Na VPS: ativa. No servidor: ausente.')).toBeTruthy();
  await click('Aplicar de novo a porta 8080');
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'reapply', vps: 1 }));
});

test('port in use says by whom and keeps what was typed', async () => {
  await ports(network(), () => ({ status: 409, body: { code: 'network.port_in_use', detail: 'nginx' } }));
  await click('Abrir uma porta');
  await userEvent.selectOptions(screen.getByLabelText('Máquina'), 'web-demo');
  await userEvent.type(screen.getByLabelText('Porta na internet'), '443');
  await userEvent.type(screen.getByLabelText(/Descrição/), 'site');
  await userEvent.click(anyDialog().getByRole('button', { name: 'Abrir porta' }));
  const alert = await screen.findByRole('alert');
  expect(alert.textContent).toContain('já está em uso');
  expect(within(alert).getByText(/nginx/).closest('details')).toBeNull();
  expect((screen.getByLabelText('Porta na internet') as HTMLInputElement).value).toBe('443');
  expect((screen.getByLabelText(/Descrição/) as HTMLInputElement).value).toBe('site');
});

test('a change made by someone else is shown without losing the form', async () => {
  let view = network();
  await openApp('/network/ports', {
    routes: networkRoutes(() => view, () => {
      view = network({ revision: 8, forwards: [forward({ target_port: 81 })] });
      return { status: 409, body: { code: 'network.stale' } };
    }),
  });
  await click('Editar a porta 8080');
  const target = screen.getByLabelText('Porta na máquina') as HTMLInputElement;
  await userEvent.clear(target);
  await userEvent.type(target, '3000');
  await click('Salvar');
  expect((await screen.findByRole('alert')).textContent).toContain('o que você digitou foi mantido');
  expect(target.value).toBe('3000');
  expect(screen.getByText('Salvo agora: 8080 TCP para web-demo, porta 81.')).toBeTruthy();
});

test('UDP says it cannot be tested and closed TCP reminds of the provider', async () => {
  await ports(
    network({
      forwards: [forward({ id: 1, port: 5000, protocol: 'udp', reach: 'not_testable' }), forward({ id: 2, port: 5001, reach: 'closed' })],
    }),
  );
  expect(await screen.findByText(/UDP: não dá para testar daqui/)).toBeTruthy();
  expect(screen.getByText(/libere a porta 5001 no site do provedor da VPS/)).toBeTruthy();
});

test('before the takeover everything is read only', async () => {
  const view = network({ editable: false, takeover: takeover({ stage: { stage: 'idle' } }) });
  await ports(view);
  const notice = (await screen.findByText(/WG Manager ainda cuida da rede/)).closest('.notice') as HTMLElement;
  expect(within(notice).getByRole('link').getAttribute('href')).toBe('/network/takeover');
  for (const name of [/Abrir uma porta/, /Editar/, /Remover/]) expect(screen.queryByRole('button', { name })).toBeNull();
  for (const [tab, name] of [['VPS', /Adicionar/], ['Cloudflare', /Adicionar|Remover|Editar|Criar/]] as const) {
    await click(tab, 'link');
    await screen.findByRole('heading', { level: 1, name: tab });
    expect(screen.queryByRole('button', { name })).toBeNull();
  }
});

test('removing a port names the port and the machine', async () => {
  const calls = await ports();
  await click('Remover a porta 8080');
  expect((await screen.findByRole('alertdialog')).textContent).toMatch(/porta 8080.*web-demo/);
  expect(opsOf(calls)).toEqual([]);
  await userEvent.click(anyDialog().getByRole('button', { name: 'Remover' }));
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'remove_forward', id: 15 }));
});

test('a refused removal is explained in the dialog', async () => {
  await ports(network(), () => ({ status: 503, body: { code: 'network.unreachable' } }));
  await click('Remover a porta 8080');
  await userEvent.click(anyDialog().getByRole('button', { name: 'Remover' }));
  expect((await anyDialog().findByRole('alert')).textContent).toContain('Nada foi alterado');
});

test('an address used by another machine is explained', async () => {
  await ports(network({ issues: [{ code: 'address_taken', forward: 15, vmid: 202 }] }));
  expect(await screen.findByText(/agora é usado por db-demo/)).toBeTruthy();
});

const detail = (over: Parameters<typeof vps>[0], change?: Parameters<typeof networkRoutes>[1]) =>
  openApp('/network/vps/1', { routes: networkRoutes(network({ vps: [vps(over)] }), change) });

test('a changed identity explains the risk and is accepted only after a second look', async () => {
  const calls = await detail({ state: 'host_key_changed', seen_host_key: 'SHA256:outra' });
  expect(await screen.findByText(/outra máquina pode estar se passando por ela/i)).toBeTruthy();
  expect(screen.getByText(/^ssh-keygen/)).toBeTruthy();
  await click('Aceitar a identidade nova');
  expect((await screen.findByRole('alertdialog')).textContent).toMatch(/SHA256:outra/);
  expect(opsOf(calls)).toEqual([]);
  await userEvent.click(anyDialog().getByRole('button', { name: 'Aceitar a identidade nova' }));
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'trust_host_key', id: 1, key: 'SHA256:outra' }));
});

test('a changed identity that was not read yet cannot be accepted', async () => {
  await detail({ state: 'host_key_changed', seen_host_key: null });
  expect(await screen.findByText(/outra máquina pode estar se passando por ela/i)).toBeTruthy();
  expect(screen.queryByRole('button', { name: /aceitar/i })).toBeNull();
});

test.each([
  ['network.failed', 'command', /journalctl -u proxhaven-helper/],
  ['network.cloudflare_denied', 'dns_left', /registro DNS continua/],
  ['network.cloudflare_unreachable', 'dns_left', /registro DNS continua/],
])('%s with %s says what to do', async (code, why, text) => {
  await ports(network(), () => ({ status: 503, body: { code, detail: why } }));
  await click('Remover a porta 8080');
  await userEvent.click(anyDialog().getByRole('button', { name: 'Remover' }));
  expect((await anyDialog().findByRole('alert')).textContent).toMatch(text);
});

test('first identity must be confirmed', async () => {
  const calls = await detail({ state: 'untrusted', seen_host_key: 'SHA256:demo' });
  expect(await screen.findByText('SHA256:demo')).toBeTruthy();
  await click('É a minha VPS, confirmar');
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'trust_host_key', id: 1, key: 'SHA256:demo' }));
});

test.each([
  ['no_wireguard', 'Instalar o WireGuard', 'install_wireguard'],
  ['not_connected', 'Conectar ao servidor', 'connect_host'],
  ['no_answer', 'Tentar de novo', 'detect_vps'],
] as const)('%s offers the next step', async (state, button, op) => {
  const calls = await detail({ state });
  await click(button);
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op, id: 1 }));
});

test('the key typed for a new VPS stays after a failure', async () => {
  const calls = await openApp('/network/vps', {
    routes: networkRoutes(network({ vps: [] }), () => ({ status: 503, body: { code: 'network.unreachable' } })),
  });
  await click('Adicionar VPS');
  await userEvent.type(screen.getByLabelText('Nome'), 'nova');
  await userEvent.type(screen.getByLabelText('Endereço'), '198.51.100.9');
  await userEvent.type(screen.getByLabelText('Chave privada do SSH'), 'chave-ficticia');
  await userEvent.click(anyDialog().getByRole('button', { name: 'Adicionar' }));
  await screen.findByRole('alert');
  expect(opsOf(calls)[0]?.op).toEqual({ op: 'add_vps', name: 'nova', host: '198.51.100.9', port: 22, user: 'root', key: 'chave-ficticia' });
  expect((screen.getByLabelText('Chave privada do SSH') as HTMLTextAreaElement).value).toBe('chave-ficticia');
});

test('device configuration is shown once and gone after leaving', async () => {
  const view = network();
  await detail({}, () => ({ body: { reply: 'device', text: '[Interface]\nPrivateKey = ficticia', view } }));
  await click('Adicionar aparelho');
  await userEvent.type(screen.getByLabelText('Nome do aparelho'), 'tablet');
  await userEvent.click(anyDialog().getByRole('button', { name: 'Adicionar' }));
  expect(await screen.findByText(/só aparece esta vez/)).toBeTruthy();
  expect(document.body.textContent).toContain('PrivateKey = ficticia');
  await click('Já guardei');
  expect(document.body.textContent).not.toContain('PrivateKey');
  await click('Portas', 'link');
  await click('VPS', 'link');
  expect(document.body.textContent).not.toContain('PrivateKey');
});

test('peers that never connected say so, and only others can be removed', async () => {
  const calls = await detail({});
  expect(await screen.findByText('Nunca conectou')).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'Remover Servidor Proxmox' })).toBeNull();
  await click('Remover celular');
  await userEvent.click(anyDialog().getByRole('button', { name: 'Remover' }));
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'remove_peer', vps: 1, key: DEVICE_KEY }));
});

test('rotating keys asks first', async () => {
  const calls = await detail({});
  await click('Trocar chaves');
  expect((await screen.findByRole('alertdialog')).textContent).toContain('30 segundos');
  expect(opsOf(calls)).toEqual([]);
});

test('removing a VPS lists the ports that will stop', async () => {
  const forwards = [forward(), forward({ id: 16, port: 9090, enabled: false, on_vps: 'disabled' })];
  const calls = await openApp('/network/vps/1', { routes: networkRoutes(network({ forwards })) });
  await click('Remover VPS');
  const box = await screen.findByRole('alertdialog');
  expect(box.textContent).toContain('8080 TCP para web-demo');
  expect(box.textContent).not.toContain('9090');
  await userEvent.click(within(box).getByRole('button', { name: 'Remover VPS' }));
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'remove_vps', id: 1, forwards: [15] }));
});

test('installing WireGuard in a container follows the task', async () => {
  let checks = 0;
  const calls = await detail({}, (op) => {
    if (op.op === 'run_guest_task') return { body: { reply: 'task', task: { id: 't1', vmid: 201, state: 'running', log: ['baixando'] } } };
    checks += 1;
    return { body: { reply: 'task', task: { id: 't1', vmid: 201, state: checks > 1 ? 'done' : 'running', log: ['baixando', 'pronto'] } } };
  });
  await click('Adicionar máquina');
  await userEvent.selectOptions(screen.getByLabelText('Máquina'), 'web-demo');
  await userEvent.click(anyDialog().getByRole('button', { name: 'Instalar' }));
  expect(await screen.findByText('Instalando em web-demo')).toBeTruthy();
  expect(await screen.findByText('Concluído em web-demo', {}, { timeout: 4000 })).toBeTruthy();
  expect(opsOf(calls)[0]?.op).toEqual({ op: 'run_guest_task', vmid: 201, task: { task: 'install_wireguard', vps: 1 } });
  expect(calls.filter((c) => (c.body as { op?: { op: string } })?.op?.op === 'show_task')[0]?.body).toEqual({ revision: null, op: { op: 'show_task', id: 't1' } });
});

test('an unknown VPS is explained', async () => {
  await openApp('/network/vps/99', { routes: networkRoutes(network()) });
  expect(await screen.findByText('Esta VPS não está mais no painel.')).toBeTruthy();
});
