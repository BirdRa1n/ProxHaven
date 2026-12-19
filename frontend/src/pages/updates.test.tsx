import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { updating } from '../api/updates';
import { openApp } from '../test/render';
import { ME } from '../test/server';
import { updates } from '../test/tools-data';
import { Notes } from '../ui/Notes';

const SHOW = 'GET /api/updates';
const START = 'POST /api/updates';
const as = (root: boolean, capability = true) => ({
  'GET /api/auth/me': () => ({ body: { ...ME, capabilities: { admin: true, root, updates: capability } } }),
});
const user = userEvent.setup();

beforeEach(() => sessionStorage.clear());
afterEach(() => updating.stop());

test('opening the dashboard offers the new version with its notes', async () => {
  await openApp('/', { routes: { ...as(true), [SHOW]: () => ({ body: updates() }) } });
  const dialog = within(await screen.findByRole('dialog', { name: 'Atualizar o ProxHaven?' }));
  expect(dialog.getByRole('heading', { name: 'Versão 99.1.0' })).toBeTruthy();
  expect(dialog.getByRole('heading', { name: 'Versão 99.0.0' })).toBeTruthy();
  expect(dialog.getByText('Light theme that follows the system.')).toBeTruthy();

  await user.click(dialog.getByRole('button', { name: 'Agora não' }));
  expect(screen.queryByRole('dialog')).toBeNull();
  await user.click(screen.getByRole('button', { name: 'Versão 99.1.0 disponível' }));
  expect(screen.getByRole('dialog')).toBeTruthy();
});

test('a dismissed version does not ask again in this visit', async () => {
  sessionStorage.setItem('proxhaven.update.later', '99.1.0');
  await openApp('/', { routes: { ...as(true), [SHOW]: () => ({ body: updates() }) } });
  expect(await screen.findByRole('button', { name: 'Versão 99.1.0 disponível' })).toBeTruthy();
  expect(screen.queryByRole('dialog')).toBeNull();
});

test('updating follows the installation and reloads when the panel is back', async () => {
  const reload = vi.spyOn(updating, 'reload').mockImplementation(() => {});
  let polls = 0;
  const calls = await openApp('/', {
    routes: {
      ...as(true),
      [SHOW]: () => {
        polls += 1;
        if (polls === 1) return { body: updates() };
        // O painel reinicia e esquece as sessões.
        return polls === 2 ? { status: 503, body: { code: 'tools.offline' } } : { status: 401, body: { code: 'auth.expired' } };
      },
      [START]: () => ({ body: updates({ installing: '99.1.0' }) }),
    },
  });
  await user.click(await screen.findByRole('button', { name: 'Atualizar agora' }));
  expect(await screen.findByText(/Baixando e instalando a versão 99.1.0/)).toBeTruthy();
  expect(calls.find((c) => c.key === START)?.body).toEqual({ version: '99.1.0' });
  await vi.waitFor(() => expect(reload).toHaveBeenCalled(), { timeout: 8000 });
  expect(screen.queryByLabelText('Senha')).toBeNull();
}, 12000);

test('a failed installation says why and can be tried again', async () => {
  const failed = { version: '99.1.0', detail: 'sha256' };
  await openApp('/', { routes: { ...as(true), [SHOW]: () => ({ body: updates({ failed }) }) } });
  expect((await screen.findByRole('alert')).textContent).toMatch(/99.1.0.*não foi instalada.*não confere com o publicado/);
  expect(screen.getByRole('button', { name: 'Atualizar agora' })).toBeTruthy();
});

test('other administrators see the notes but only root updates', async () => {
  await openApp('/', { routes: { ...as(false), [SHOW]: () => ({ body: updates() }) } });
  const dialog = within(await screen.findByRole('dialog'));
  expect(dialog.getByText(/entre como root@pam/)).toBeTruthy();
  expect(dialog.queryByRole('button', { name: 'Atualizar agora' })).toBeNull();
});

test('nothing is asked when up to date, without an answer or without the right', async () => {
  for (const routes of [
    { ...as(true), [SHOW]: () => ({ body: updates({ releases: [] }) }) },
    { ...as(true), [SHOW]: () => ({ status: 503, body: { code: 'update.offline' } }) },
    { ...as(true, false) },
  ]) {
    const calls = await openApp('/', { routes });
    await screen.findByRole('heading', { level: 1 });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(calls.some((c) => c.key === SHOW)).toBe(SHOW in routes);
    cleanup();
  }
});

test('notes never become markup of the page', () => {
  const text = '### Added\n\n- **Bold** and `code`\n  continues here.\n- [site](https://example.com) [bad](javascript:alert(1))\n\n<img src=x onerror=alert(1)>';
  const { container } = render(<Notes text={text} />);
  expect(screen.getByRole('heading', { level: 4, name: 'Added' })).toBeTruthy();
  expect(container.querySelector('strong')?.textContent).toBe('Bold');
  expect(container.querySelector('li')?.textContent).toBe('Bold and code continues here.');
  expect([...container.querySelectorAll('a')].map((a) => a.getAttribute('href'))).toEqual(['https://example.com']);
  expect(container.querySelector('img')).toBeNull();
  expect(container.textContent).toContain('<img src=x onerror=alert(1)>');
});
