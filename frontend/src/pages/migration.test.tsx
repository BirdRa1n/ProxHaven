import { act, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import type { MigrationReport } from '../api/types';
import { LANGUAGES, setLanguage } from '../i18n';
import { openApp } from '../test/render';

const REPORT: MigrationReport = {
  counts: { vps: { total: 2, ready: 2 }, rules: { total: 17, ready: 11 } },
  issues: [
    { code: 'disabled_but_active_on_host', port: 1080, protocol: 'tcp' },
    { code: 'disabled_but_active_on_host', port: 1500, protocol: 'udp' },
    { code: 'host_rule_without_record', port: 443, protocol: 'tcp', target: '10.0.0.9' },
    { code: 'unknown_target', port: 8010, target: '10.0.0.5' },
    { code: 'tunnel_without_guest', name: 'tunel-demo' },
    { code: 'guest_missing', vmid: 999, name: 'antigo' },
    { code: 'missing_secret', entity: 'tunnels', name: 'sem-token' },
  ],
};

test('migration_lists_every_issue', async () => {
  await openApp('/migration', { routes: { 'GET /api/migration': () => ({ body: REPORT }) } });
  await screen.findByRole('table');
  for (const language of LANGUAGES) {
    act(() => setLanguage(language));
    const issues = document.querySelector('[data-issues]')!;
    expect(issues.textContent, language).not.toMatch(/migration\.|{{/);
    for (const value of ['1080', '1500', '443', '10.0.0.9', '8010', 'tunel-demo', '999', 'sem-token']) {
      expect(issues.textContent, `${language} ${value}`).toContain(value);
    }
    expect(within(issues as HTMLElement).getAllByRole('heading', { level: 3 }).length).toBe(6);
  }
});

test('migration counts are listed', async () => {
  await openApp('/migration', { routes: { 'GET /api/migration': () => ({ body: REPORT }) } });
  expect((await screen.findByRole('row', { name: /Encaminhamentos/ })).textContent).toBe('Encaminhamentos1711');
});

test('nothing to migrate is explained', async () => {
  await openApp('/migration', {
    routes: { 'GET /api/migration': () => ({ status: 404, body: { code: 'migration.not_installed' } }) },
  });
  expect((await screen.findByRole('alert')).textContent).toContain('não está instalado');
});
