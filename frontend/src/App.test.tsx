import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, test } from 'vitest';
import { App } from './App';
import { network, takeover } from './test/data';
import { FakeEvents, ME, mockApi } from './test/server';

const REALMS = [
  { id: 'pve', comment: 'Proxmox VE', default: false },
  { id: 'pam', comment: 'Linux PAM', default: true },
];
const expired = { status: 401, body: { code: 'auth.expired' } };

beforeEach(() => {
  FakeEvents.install();
  history.replaceState(null, '', '/');
});

async function fillLogin() {
  const user = userEvent.setup();
  await user.type(await screen.findByLabelText('Usuário'), 'admin');
  await user.type(screen.getByLabelText('Senha'), 'segredo');
  await user.click(screen.getByRole('button', { name: 'Entrar' }));
  return user;
}

test('expired_session_returns_to_page', async () => {
  let valid = true;
  const calls = mockApi({
    'GET /api/auth/me': () => (valid ? { body: ME } : expired),
    'GET /api/auth/realms': () => ({ body: REALMS }),
    'POST /api/auth/login': () => {
      valid = true;
      return { body: { totp: false } };
    },
    'GET /api/network': () => (valid ? { body: network({ takeover: takeover({ stage: { stage: 'idle' } }) }) } : expired),
  });
  history.replaceState(null, '', '/network/takeover');
  render(<App />);
  await screen.findByRole('heading', { name: 'Troca do WG Manager' });

  valid = false;
  const events = await FakeEvents.opened();
  events.emit('expired', {});
  expect(await screen.findByText(/Sua sessão terminou/)).toBeTruthy();
  expect(events.readyState).toBe(2);

  await fillLogin();
  await screen.findByRole('heading', { name: 'Troca do WG Manager' });
  expect(location.pathname).toBe('/network/takeover');
  expect(calls.find((c) => c.key === 'POST /api/auth/login')?.body).toEqual({
    username: 'admin',
    realm: 'pam',
    password: 'segredo',
  });
});

test('login_asks_totp_only_when_needed', async () => {
  let entered = false;
  mockApi({
    'GET /api/auth/me': () => (entered ? { body: ME } : expired),
    'GET /api/auth/realms': () => ({ body: REALMS }),
    'POST /api/auth/login': () => ({ body: { totp: true } }),
    'POST /api/auth/totp': (body) => {
      entered = (body as { code: string }).code === '123456';
      return entered ? { body: { totp: false } } : { status: 401, body: { code: 'auth.totp_invalid' } };
    },
  });
  render(<App />);
  await screen.findByLabelText('Usuário');
  expect(screen.queryByLabelText('Código')).toBeNull();
  const user = await fillLogin();
  const code = await screen.findByLabelText('Código');
  await user.type(code, '000000');
  await user.click(screen.getByRole('button', { name: 'Confirmar' }));
  expect((await screen.findByRole('alert')).textContent).toContain('Código incorreto');
  await user.clear(code);
  await user.type(code, '123456');
  await user.click(screen.getByRole('button', { name: 'Confirmar' }));
  await screen.findByRole('navigation', { name: 'Menu principal' });
});

test('login recovers when Proxmox comes back', async () => {
  let online = false;
  mockApi({
    'GET /api/auth/me': () => expired,
    'GET /api/auth/realms': () => (online ? { body: REALMS } : { status: 503, body: { code: 'pve.unreachable' } }),
  });
  render(<App />);
  expect((await screen.findByRole('alert')).textContent).toContain('O Proxmox não está respondendo.');
  online = true;
  await userEvent.click(screen.getByRole('button', { name: 'Tentar de novo' }));
  expect(await screen.findByRole('option', { name: 'Linux PAM' })).toBeTruthy();
  expect(screen.queryByRole('alert')).toBeNull();
});

test('wrong password is explained', async () => {
  mockApi({
    'GET /api/auth/me': () => expired,
    'GET /api/auth/realms': () => ({ body: REALMS }),
    'POST /api/auth/login': () => ({ status: 401, body: { code: 'auth.invalid' } }),
  });
  render(<App />);
  await screen.findByLabelText('Usuário');
  expect(screen.queryByText(/Sua sessão terminou/)).toBeNull();
  await fillLogin();
  expect((await screen.findByRole('alert')).textContent).toBe('Usuário ou senha incorretos.');
});

test('saved language wins and changing it is saved', async () => {
  const calls = mockApi({
    'GET /api/auth/me': () => ({ body: { ...ME, language: 'es' } }),
    'PUT /api/prefs': () => ({ status: 204 }),
  });
  render(<App />);
  await screen.findByRole('navigation', { name: 'Menú principal' });
  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Idioma' }), 'English');
  await screen.findByRole('navigation', { name: 'Main menu' });
  const saved = calls.find((c) => c.key === 'PUT /api/prefs');
  expect(saved?.body).toEqual({ language: 'en' });
  expect(saved?.headers.get('x-csrf-token')).toBe('token');
});

test('network is hidden from limited accounts', async () => {
  mockApi({ 'GET /api/auth/me': () => ({ body: { ...ME, capabilities: { admin: false } } }) });
  render(<App />);
  await screen.findByRole('link', { name: 'Painel' });
  await waitFor(() => expect(screen.queryByRole('link', { name: 'Rede' })).toBeNull());
});
