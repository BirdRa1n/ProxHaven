import { updates } from '../../frontend/src/test/tools-data';
import { expect, loginRoot, test } from './base';

test('a versão nova é oferecida, instalada e a página recarrega', async ({ page, t }) => {
  let asked = 0;
  await page.route('**/api/updates', async (route) => {
    if (route.request().method() === 'POST') return route.fulfill({ json: updates({ installing: '99.1.0' }) });
    asked += 1;
    if (asked === 1) return route.fulfill({ json: updates() });
    // Depois de reiniciar, o painel responde com a versão nova.
    return route.fulfill({ json: updates({ current: '99.1.0', releases: [] }) });
  });
  await loginRoot(page, t);
  const dialog = page.getByRole('dialog', { name: t('update.title') });
  await expect(dialog.getByRole('heading', { name: t('update.version', { version: '99.1.0' }) })).toBeVisible();
  await page.evaluate(() => Object.assign(window, { old: true }));
  await dialog.getByRole('button', { name: t('update.now') }).click();
  await expect(page.getByText(t('update.installing', { version: '99.1.0' }))).toBeVisible();
  await page.waitForFunction(() => !('old' in window));
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(0);
});

test('sem resposta do GitHub o painel abre normalmente', async ({ page, t }) => {
  const answer = page.waitForResponse('**/api/updates');
  await loginRoot(page, t);
  expect((await answer).status()).toBe(503);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(0);
});
