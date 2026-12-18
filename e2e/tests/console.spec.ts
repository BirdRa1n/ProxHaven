import { expect, login, test } from './base';

test('digita no console e vê a resposta', async ({ page, t }) => {
  await login(page, t, '/machines/pve/lxc/201');
  await page.getByRole('link', { name: t('action.console') }).click();
  await expect(page.getByText(t('console.connected'), { exact: true })).toBeVisible();
  await page.keyboard.type('ola-proxhaven');
  // O simulador devolve o que recebe; cada letra volta como "0:1:letra".
  await expect(page.locator('.xterm-rows')).toContainText('0:1:v0:1:e0:1:n');
  await page.getByRole('link', { name: t('console.back') }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'web-demo' })).toBeVisible();
});
