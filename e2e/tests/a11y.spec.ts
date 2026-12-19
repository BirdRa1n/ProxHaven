import { writeFileSync } from 'node:fs';
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { updates } from '../../frontend/src/test/tools-data';
import { expect, login, loginRoot, test } from './base';
import { mockNetwork, network } from './network';
import { area, mockTools } from './tools';

async function check(page: Page, name: string) {
  const { violations } = await new AxeBuilder({ page }).analyze();
  const serious = violations.filter((v) => v.impact === 'serious' || v.impact === 'critical');
  expect(serious.map((v) => `${v.id}: ${v.nodes.map((n) => n.target).join(' | ')}`), name).toEqual([]);
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow, `${name}: rolagem horizontal`).toBe(0);
  if (process.env.E2E_SCREENSHOTS) {
    const project = test.info().project.name.replaceAll(' ', '-');
    await page.screenshot({ path: `${process.env.E2E_SCREENSHOTS}/${name}-${project}.png`, fullPage: true });
  }
}

test('todas as telas são acessíveis e cabem na largura', async ({ page, t }) => {
  await mockNetwork(page, () => network());
  await page.goto('/');
  await expect(page.getByLabel(t('login.password'))).toBeVisible();
  await check(page, 'entrada');
  await login(page, t);
  await expect(page.getByRole('slider', { name: t('metric.network') })).toBeVisible();
  await check(page, 'painel');
  const visit = async (path: string, ready: () => Promise<void>, name: string) => {
    await page.goto(path);
    await ready();
    await check(page, name);
  };
  const heading = (name: string) => async () => expect(page.getByRole('heading', { level: 1, name })).toBeVisible();
  await visit('/machines', async () => expect(page.getByRole('table')).toBeVisible(), 'maquinas');
  await visit('/machines/pve/lxc/201', async () => expect(page.getByRole('slider').nth(2)).toBeVisible(), 'maquina');
  await page.getByRole('button', { name: t('action.stop') }).click();
  await check(page, 'confirmacao');
  await visit('/machines/pve/lxc/202', heading('db-demo'), 'maquina-desligada');
  await visit('/machines/pve/qemu/301', heading('vm-demo'), 'vm');
  await visit('/machines/pve/lxc/999', heading(t('guest.removed')), 'removida');
  await visit('/network/ports', heading(t('net.ports')), 'rede-portas');
  await visit('/network/vps/1', heading('vps-demo'), 'rede-vps');
  await visit('/network/cloudflare', heading(t('net.cloudflare')), 'rede-cloudflare');
  await visit('/network/takeover', heading(t('net.takeover')), 'rede-troca');
  await visit(
    '/machines/pve/lxc/201/console',
    async () => expect(page.getByText(t('console.connected'), { exact: true })).toBeVisible(),
    'console',
  );
});

test('as telas do servidor e dos containers são acessíveis', async ({ page, t }) => {
  await mockTools(page);
  await loginRoot(page, t, '/server/usage');
  const visit = async (path: string, ready: () => Promise<void>, name: string) => {
    await page.goto(path);
    await ready();
    await check(page, name);
  };
  const text = (value: string) => async () => expect(page.getByText(value, { exact: true }).first()).toBeVisible();
  await visit('/server/usage', text(t('usage.disks')), 'servidor-uso');
  await visit('/server/terminal', async () => expect(page.getByText(t('console.connected'))).toBeVisible(), 'servidor-terminal');
  await visit('/account', text(t('account.logins')), 'conta');
  await page.route('**/api/updates', (route) => route.fulfill({ json: updates() }));
  await visit('/', async () => expect(page.getByRole('dialog', { name: t('update.title') })).toBeVisible(), 'atualizacao');
  await page.getByRole('button', { name: t('update.later') }).click();
  await visit('/machines/pve/lxc/201/docker', text('nginx:latest'), 'docker');
  await visit('/server/interfaces', text('vmbr0'), 'servidor-interfaces');
  await page.getByRole('button', { name: t('hostnet.edit_name', { name: 'vmbr0' }) }).click();
  await check(page, 'servidor-interface-editar');

  writeFileSync(`${area}/${test.info().project.name}.conf`, 'porta = 80\n');
  await visit(`/server/files?path=${encodeURIComponent(area)}`, text(`${test.info().project.name}.conf`), 'arquivos');
  await page.getByRole('button', { name: t('files.actions_of', { name: `${test.info().project.name}.conf` }) }).click();
  await check(page, 'arquivos-item');
  await page.getByRole('button', { name: t('app.close'), exact: true }).click();
  await page.getByRole('button', { name: `${test.info().project.name}.conf`, exact: true }).click();
  await expect(page.getByRole('textbox')).toHaveValue('porta = 80\n');
  await check(page, 'arquivos-editor');
});
