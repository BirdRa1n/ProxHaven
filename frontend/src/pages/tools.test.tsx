import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, test, vi } from 'vitest';
import { lineEnding } from '../files/paths';
import { docker, entry, folder, hostNet, hostInterface, usage } from '../test/tools-data';
import { openApp } from '../test/render';
import { type Handler, ME } from '../test/server';
import type { FileOp, HostNetOp } from '../api/tools-types';

const FILES = 'POST /api/files/host';
const CONTENT = 'PUT /api/files/host/content';
const UNLOCK = 'POST /api/auth/unlock';
const NET = 'POST /api/host-network';
const DOCKER = 'POST /api/docker/201';
const user = userEvent.setup();
const refused = (code: string, detail?: string) => ({ status: 409, body: { code, detail } });
const button = (name: string | RegExp) => screen.findByRole('button', { name });
const click = async (name: string | RegExp) => user.click(await button(name));

/** Responde cada operação de arquivo pelo nome. */
const ops =
  (answers: Partial<Record<FileOp['op'], Handler>>): Handler =>
  (body) =>
    answers[(body as FileOp).op]?.(body) ?? { body: { type: 'done' } };

const text = (over = {}) => ({ type: 'text', path: '/app.conf', text: 'a=1\n', version: 'v1', mode: 0o644, read_only: false, ...over });
const listing = () => ({ body: folder({ entries: [entry()] }) });

test('a locked area asks once and then continues the same request', async () => {
  let open = false;
  const calls = await openApp('/server/files', {
    routes: {
      [FILES]: () => (open ? { body: folder() } : refused('auth.locked')),
      [UNLOCK]: () => {
        open = true;
        return { status: 204 };
      },
    },
  });
  const dialog = within(await screen.findByRole('dialog', { name: 'Área protegida' }));
  await user.type(dialog.getByLabelText('Senha de admin@pve'), 'segredo');
  await user.type(dialog.getByLabelText('Código'), '123456');
  await user.click(dialog.getByRole('button', { name: 'Liberar' }));
  expect(await screen.findByRole('link', { name: 'etc' })).toBeTruthy();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(calls.filter((c) => c.key === UNLOCK).map((c) => c.body)).toEqual([{ password: 'segredo', code: '123456' }]);
});

test('without a second factor the window says how to enroll', async () => {
  await openApp('/server/files', {
    routes: { [FILES]: () => refused('auth.locked'), [UNLOCK]: () => ({ status: 403, body: { code: 'auth.tfa_required' } }) },
  });
  const dialog = within(await screen.findByRole('dialog'));
  await user.type(dialog.getByLabelText('Senha de admin@pve'), 'x');
  await user.type(dialog.getByLabelText('Código'), '1');
  await user.click(dialog.getByRole('button', { name: 'Liberar' }));
  expect(await dialog.findByText(/Add > TOTP/)).toBeTruthy();
  await user.click(dialog.getByRole('button', { name: 'Fechar' }));
  expect((await screen.findByRole('alert')).textContent).toContain('Esta área está bloqueada');
});

test('only root@pam sees the server areas', async () => {
  const calls = await openApp('/server/files', {
    routes: { 'GET /api/auth/me': () => ({ body: { ...ME, capabilities: { admin: true, root: false } } }) },
  });
  expect(await screen.findByText(/Só a conta root@pam/)).toBeTruthy();
  expect(screen.queryByRole('link', { name: 'Arquivos' })).toBeNull();
  expect(calls.some((c) => c.key === FILES)).toBe(false);
});

test('folders come first and numbers are in order', async () => {
  await openApp('/server/files', { routes: { [FILES]: () => ({ body: folder() }) } });
  await screen.findByRole('link', { name: 'etc' });
  const names = screen.getAllByRole('row').slice(1).map((row) => within(row).getAllByRole('cell')[0]!.textContent);
  expect(names).toEqual(['etc', 'item2.txt', 'item10.txt']);
});

test('a folder opens by its address', async () => {
  const calls = await openApp('/server/files?path=%2Fsrv%2Fa%20b', { routes: { [FILES]: listing } });
  await button('app.conf');
  expect(calls.find((c) => c.key === FILES)?.body).toEqual({ op: 'list', path: '/srv/a b' });
  expect(screen.getByRole('link', { name: 'srv' }).getAttribute('href')).toContain('path=%2Fsrv');
});

test('saving sends the version that was opened', async () => {
  const calls = await openApp('/server/files', {
    routes: { [FILES]: ops({ list: listing, read: () => ({ body: text() }) }), [CONTENT]: () => ({ body: { type: 'saved', version: 'v2' } }) },
  });
  await click('app.conf');
  const area = await screen.findByLabelText('Conteúdo de app.conf');
  await user.type(area, 'ação');
  await click('Salvar');
  expect(await screen.findByText(/^Salvo\./)).toBeTruthy();
  expect(calls.find((c) => c.key === CONTENT)?.body).toEqual({ op: 'write', path: '/app.conf', version: 'v1', content: 'a=1\nação' });
});

test('a file changed meanwhile is only replaced on request', async () => {
  let version = 'v1';
  const calls = await openApp('/server/files', {
    routes: {
      [FILES]: ops({ list: listing, read: () => ({ body: text({ version }) }) }),
      [CONTENT]: (body) => ((body as { version: string }).version === version ? { body: { version: 'v3' } } : refused('files.changed')),
    },
  });
  await click('app.conf');
  await user.type(await screen.findByLabelText('Conteúdo de app.conf'), 'b=2');
  version = 'v2';
  await click('Salvar');
  expect((await screen.findByRole('alert')).textContent).toContain('mudou no servidor');
  await click('Salvar a minha por cima');
  expect(await screen.findByText(/^Salvo\./)).toBeTruthy();
  expect(calls.filter((c) => c.key === CONTENT).map((c) => (c.body as { version: string }).version)).toEqual(['v1', 'v2']);
});

test('closing with unsaved changes asks first', async () => {
  await openApp('/server/files', { routes: { [FILES]: ops({ list: listing, read: () => ({ body: text() }) }) } });
  await click('app.conf');
  await user.type(await screen.findByLabelText('Conteúdo de app.conf'), 'x');
  await click('Fechar');
  const ask = within(await screen.findByRole('alertdialog', { name: 'Descartar as mudanças?' }));
  await user.click(ask.getByRole('button', { name: 'Descartar' }));
  expect(screen.queryByLabelText('Conteúdo de app.conf')).toBeNull();
});

test('windows line endings survive an edit', async () => {
  expect([lineEnding('a\nb'), lineEnding('a\r\nb\r\n'), lineEnding('a\r\nb\n')]).toEqual(['\n', '\r\n', null]);
  const calls = await openApp('/server/files', {
    routes: { [FILES]: ops({ list: listing, read: () => ({ body: text({ text: 'a\r\nb\r\n' }) }) }), [CONTENT]: () => ({ body: { version: 'v2' } }) },
  });
  await click('app.conf');
  await user.type(await screen.findByLabelText('Conteúdo de app.conf'), 'c');
  await click('Salvar');
  await waitFor(() => expect(calls.find((c) => c.key === CONTENT)?.body).toMatchObject({ content: 'a\r\nb\r\nc' }));
});

const dropped = (files: File[]) => ({ dataTransfer: { files, items: [], types: ['Files'] } });

test('a dropped file goes up in parts', async () => {
  const calls = await openApp('/server/files', {
    routes: {
      [FILES]: listing,
      [CONTENT]: (body) => {
        const { offset, size, content } = body as { offset: number; size: number; content: Blob };
        const received = offset + content.size;
        return { body: { type: 'uploaded', received, done: received === size } };
      },
    },
  });
  await button('app.conf');
  const size = 4 * 1024 * 1024 + 10;
  fireEvent.drop(screen.getByRole('region', { name: 'Arquivos' }), dropped([new File([new Uint8Array(size)], 'fotografia ç.bin')]));
  expect(await screen.findByText('Enviado')).toBeTruthy();
  const parts = calls.filter((c) => c.key === CONTENT).map((c) => c.body as Record<string, unknown>);
  expect(parts.map((p) => [p.offset, p.size, p.name, p.dir])).toEqual([
    [0, size, 'fotografia ç.bin', '/'],
    [4 * 1024 * 1024, size, 'fotografia ç.bin', '/'],
  ]);
  expect(parts[0]!.upload).toMatch(/^[0-9a-f]{32}$/);
  expect(parts[1]!.upload).toBe(parts[0]!.upload);
  // A pasta é relida para mostrar o arquivo.
  expect(calls.filter((c) => c.key === FILES).length).toBe(2);
});

test('an existing file is replaced only after asking', async () => {
  const calls = await openApp('/server/files', {
    routes: {
      [FILES]: listing,
      [CONTENT]: (body) => ((body as { replace: boolean }).replace ? { body: { received: 3, done: true } } : refused('files.exists')),
    },
  });
  await button('app.conf');
  fireEvent.drop(screen.getByRole('region', { name: 'Arquivos' }), dropped([new File(['abc'], 'app.conf')]));
  expect(await screen.findByText('Já existe um arquivo com este nome')).toBeTruthy();
  await click('Substituir');
  expect(await screen.findByText('Enviado')).toBeTruthy();
  expect(calls.filter((c) => c.key === CONTENT)).toHaveLength(2);
});

test('an item is moved, gets permissions and goes to the trash', async () => {
  const calls = await openApp('/server/files', { routes: { [FILES]: ops({ list: listing }) } });
  const open = () => click('Ações de app.conf');
  await open();
  const target = await screen.findByLabelText('Nome e pasta');
  await user.clear(target);
  await user.type(target, '/srv/novo.conf');
  await click('Renomear ou mover');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  await open();
  const mode = await screen.findByLabelText('Permissões');
  await user.clear(mode);
  await user.type(mode, '600');
  await click('Mudar permissões');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  await open();
  await click('Mover para a lixeira');
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(calls.filter((c) => c.key === FILES).map((c) => c.body).filter((b) => (b as FileOp).op !== 'list')).toEqual([
    { op: 'move', from: '/app.conf', to: '/srv/novo.conf' },
    { op: 'permissions', path: '/app.conf', mode: 0o600 },
    { op: 'trash', path: '/app.conf' },
  ]);
});

test('a previous version comes back beside the current file', async () => {
  const trash = { id: 'x1', path: '/app.conf', at: 1_760_000_000, previous: true, kind: 'file', size: 4 };
  const calls = await openApp('/server/files', { routes: { [FILES]: ops({ list: listing, trash_list: () => ({ body: { entries: [trash] } }) }) } });
  await button('app.conf');
  await click('Lixeira');
  expect(await screen.findByText('Versão anterior')).toBeTruthy();
  await click('Restaurar app.conf');
  await click('Restaurar');
  await waitFor(() => expect(calls.map((c) => c.body)).toContainEqual({ op: 'restore', path: '/app.conf.old', id: 'x1' }));
});

test('a read-only folder offers no changes', async () => {
  await openApp('/server/files?path=/proc', { routes: { [FILES]: () => ({ body: folder({ path: '/proc', read_only: true, entries: [entry()] }) }) } });
  await click('Ações de app.conf');
  expect(screen.queryByLabelText('Nome e pasta')).toBeNull();
  expect(screen.queryByRole('button', { name: 'Mover para a lixeira' })).toBeNull();
  expect(((await button('Enviar arquivos')) as HTMLButtonElement).disabled).toBe(true);
});

const dockerRoutes = (change?: Handler): Record<string, Handler> => ({
  [DOCKER]: (body) => {
    const { op } = body as { op: string };
    if (op === 'show') return { body: { type: 'overview', ...docker() } };
    if (op === 'stats') return { body: { containers: [{ id: 'aaaaaaaaaaaa', cpu: 12.5, memory: '50MiB / 2GiB', memory_percent: 2.4, network: '1MB / 2MB', disk: '0B / 0B' }] } };
    if (op === 'progress') return { body: { pull: null } };
    return change?.(body) ?? { body: { type: 'done' } };
  },
});
const changes = (calls: Awaited<ReturnType<typeof openApp>>) =>
  calls.filter((c) => c.key === DOCKER).map((c) => c.body as { op: string }).filter((b) => !['show', 'stats', 'progress'].includes(b.op));

test('docker containers show use, and stopping asks first', async () => {
  const calls = await openApp('/machines/pve/lxc/201/docker', { routes: dockerRoutes() });
  const row = within((await screen.findByText('web')).closest('tr')!);
  expect(await row.findByText('12,5%')).toBeTruthy();
  expect(row.getByText('Rodando')).toBeTruthy();
  await click('Parar web');
  expect(changes(calls)).toEqual([]);
  await user.click(within(await screen.findByRole('alertdialog', { name: 'Parar web?' })).getByRole('button', { name: 'Parar' }));
  await waitFor(() => expect(changes(calls)).toEqual([{ op: 'stop', id: 'aaaaaaaaaaaa' }]));
  expect(await button('Iniciar job')).toBeTruthy();
});

test('an image in use cannot be removed, and unused ones can', async () => {
  const calls = await openApp('/machines/pve/lxc/201/docker', { routes: dockerRoutes(() => ({ body: { type: 'pruned', freed: '80MB' } })) });
  await button('Atualizar nginx:latest');
  expect(screen.queryByRole('button', { name: 'Remover nginx:latest' })).toBeNull();
  await click('Remover não usadas');
  await user.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Remover não usadas' }));
  expect(await screen.findByText('Espaço liberado: 80MB')).toBeTruthy();
  expect(changes(calls)).toEqual([{ op: 'prune' }]);
});

test('a container without docker says so', async () => {
  await openApp('/machines/pve/lxc/201/docker', { routes: { [DOCKER]: () => refused('docker.missing') } });
  expect(await screen.findByText('Não há Docker em funcionamento neste container.')).toBeTruthy();
});

test('the machine page shows its disks and traffic', async () => {
  await openApp('/machines/pve/lxc/201', { routes: { 'GET /api/usage/201': () => ({ body: usage() }) } });
  const disks = within(await screen.findByRole('region', { name: 'Discos' }));
  expect(disks.getByText('8 GB de 32 GB')).toBeTruthy();
  expect(screen.getByText('3 GB recebidos, 1 GB enviados')).toBeTruthy();
  expect(screen.getByRole('link', { name: 'Docker' }).getAttribute('href')).toBe('/machines/pve/lxc/201/docker');
});

test('a network change counts down until it is confirmed', async () => {
  const soon = () => hostNet({ undo_at: Math.floor(Date.now() / 1000) + 100, trying: 'vmbr0', interfaces: [hostInterface({ v4: { mode: 'static', address: '192.0.2.20/24', gateway: null } })] });
  let net = hostNet();
  const sent: HostNetOp[] = [];
  await openApp('/server/interfaces', {
    routes: {
      [NET]: (body) => {
        const op = body as HostNetOp;
        if (op.op !== 'show') sent.push(op);
        if (op.op === 'apply') net = soon();
        if (op.op === 'confirm') net = hostNet({ revision: 'def' });
        return { body: net };
      },
    },
  });
  await click('Editar vmbr0');
  const address = await screen.findByLabelText('Endereço IPv4');
  await user.clear(address);
  await user.type(address, '192.0.2.20/24');
  await user.clear(screen.getByLabelText('Gateway IPv4'));
  await user.selectOptions(screen.getByLabelText('IPv6'), 'auto');
  await click('Aplicar e testar');
  expect((await screen.findByRole('timer')).textContent).toMatch(/Testando a mudança em vmbr0\. Ela volta em \d+ segundos/);
  expect(screen.getByText(/https:\/\/192\.0\.2\.20:/)).toBeTruthy();
  expect(((await button('Editar vmbr0')) as HTMLButtonElement).disabled).toBe(true);
  await click('Manter a mudança');
  await waitFor(() => expect(screen.queryByRole('timer')).toBeNull());
  expect(sent).toEqual([
    { op: 'apply', revision: 'abc', name: 'vmbr0', enabled: true, v4: { mode: 'static', address: '192.0.2.20/24', gateway: null }, v6: { mode: 'auto' } },
    { op: 'confirm' },
  ]);
});

test('a refused network change keeps what was typed and says why', async () => {
  await openApp('/server/interfaces', {
    routes: { [NET]: (body) => ((body as HostNetOp).op === 'show' ? { body: hostNet() } : refused('hostnet.invalid', 'gateway')) },
  });
  await click('Editar vmbr0');
  await click('Aplicar e testar');
  expect((await screen.findByRole('alert')).textContent).toContain('O gateway precisa estar na mesma rede');
  expect((screen.getByLabelText('Endereço IPv4') as HTMLInputElement).value).toBe('192.0.2.10/24');
});

test('losing the connection while applying keeps following the change', async () => {
  let down = false;
  let net = hostNet();
  await openApp('/server/interfaces', {
    routes: {
      [NET]: (body) => {
        if ((body as HostNetOp).op === 'apply') {
          down = true;
          net = hostNet({ undo_at: Math.floor(Date.now() / 1000) + 100, trying: 'vmbr0' });
        }
        if (down) throw new TypeError('sem rede');
        return { body: net };
      },
    },
  });
  await click('Editar vmbr0');
  await screen.findByLabelText('Endereço IPv4');
  vi.useFakeTimers({ shouldAdvanceTime: true });
  try {
    fireEvent.click(screen.getByRole('button', { name: 'Aplicar e testar' }));
    expect(await screen.findByText(/a anterior volta em até 2 minutos/)).toBeTruthy();
    down = false;
    await act(() => vi.advanceTimersByTimeAsync(4_100));
    expect(await screen.findByRole('timer')).toBeTruthy();
  } finally {
    vi.useRealTimers();
  }
});

test('the account page lists recent sign-ins', async () => {
  await openApp('/account', { routes: { 'GET /api/auth/logins': () => ({ body: [{ at: '2026-12-19T12:00:00Z', ip: '203.0.113.7' }] }) } });
  expect(await screen.findByText('203.0.113.7')).toBeTruthy();
});
