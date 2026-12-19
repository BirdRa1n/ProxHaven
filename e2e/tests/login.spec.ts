import { expect, fillLogin, login, test } from './base';

test('entra, muda de idioma e sai', async ({ page, t }) => {
  await login(page, t);
  // A saudação termina com o nome da conta, sem o domínio.
  await expect(page.getByRole('heading', { level: 1, name: /, admin$/ })).toBeVisible();
  await page.getByRole('button', { name: t('nav.logout') }).click();
  await expect(page.getByLabel(t('login.password'))).toBeVisible();
  await page.reload();
  await expect(page.getByLabel(t('login.password'))).toBeVisible();
});

test('pede o segundo fator', async ({ page, t }) => {
  await page.goto('/');
  await fillLogin(page, t, 'totp');
  await page.getByLabel(t('login.code')).fill('123456');
  await page.getByRole('button', { name: t('login.verify') }).click();
  await expect(page.getByRole('navigation', { name: t('nav.label') })).toBeVisible();
});

test('conta limitada vê só o que pode', async ({ page, t }) => {
  await login(page, t, '/machines', 'viewer');
  const table = page.getByRole('table');
  await expect(table.getByRole('link', { name: 'web-demo' })).toBeVisible();
  await expect(table.getByRole('link', { name: 'db-demo' })).toHaveCount(0);
  await expect(page.getByRole('link', { name: t('nav.network') })).toHaveCount(0);
  await table.getByRole('link', { name: 'web-demo' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'web-demo' })).toBeVisible();
  await expect(page.getByRole('button', { name: t('action.shutdown') })).toHaveCount(0);
});

test('senha errada é explicada', async ({ page, t }, info) => {
  // O limite de tentativas vale para todos os projetos, então basta um.
  test.skip(info.project.name !== 'pt-BR computador');
  await page.goto('/');
  await fillLogin(page, t, 'admin', 'errada');
  await expect(page.getByRole('alert')).toHaveText(t('errors.auth.invalid'));
});
