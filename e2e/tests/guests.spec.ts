import { expect, login, test } from './base';

const GUEST = '/machines/pve/lxc/201';

test('desliga e liga uma máquina', async ({ page, t }) => {
  await login(page, t, GUEST);
  await page.getByRole('button', { name: t('action.shutdown') }).click();
  const dialog = page.getByRole('alertdialog', { name: t('action.confirm.shutdown', { name: 'web-demo' }) });
  await dialog.getByRole('button', { name: t('action.shutdown') }).click();
  await expect(page.getByText(t('action.done.shutdown'))).toBeVisible();
  const start = page.getByRole('button', { name: t('action.start'), exact: true });
  await expect(start).toBeVisible();
  await expect(page.getByText(t('guest.ip_stopped'))).toBeVisible();
  await start.click();
  await expect(page.getByText(t('action.done.start'))).toBeVisible();
  await expect(page.getByRole('button', { name: t('action.shutdown') })).toBeVisible();
  await expect(page.getByText('192.0.2.21', { exact: true })).toBeVisible();
});

test('tela da máquina só com o teclado', async ({ page, t }) => {
  await login(page, t, GUEST);
  const button = page.getByRole('button', { name: t('action.reboot') });
  await expect(button).toBeVisible();
  const reach = async (focused: () => Promise<boolean>) => {
    for (let i = 0; i < 60; i += 1) {
      if (await focused()) return;
      await page.keyboard.press('Tab');
    }
    throw new Error('elemento não alcançado com Tab');
  };
  await reach(() => button.evaluate((e) => e === document.activeElement));
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('alertdialog');
  await expect(dialog.getByRole('button', { name: t('app.cancel') })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(button).toBeFocused();

  const chart = page.getByRole('slider', { name: t('metric.cpu') });
  await reach(() => chart.evaluate((e) => e === document.activeElement));
  const before = await chart.getAttribute('aria-valuetext');
  await page.keyboard.press('Home');
  await expect(chart).not.toHaveAttribute('aria-valuetext', before!);
});

test('mostra a simulação da migração', async ({ page, t }) => {
  await login(page, t, '/migration');
  await expect(page.getByRole('row', { name: t('migration.entity.rules') })).toContainText('17');
  await expect(page.getByText(t('migration.issue.host_rule_without_record.title'))).toBeVisible();
});

test('oito abas abertas continuam funcionando', async ({ page, context, t }) => {
  // Cada aba mantém um canal ao vivo. Com HTTP/1.1, a sétima nem carregaria.
  await login(page, t);
  for (let i = 0; i < 7; i += 1) {
    const tab = await context.newPage();
    await tab.goto(GUEST);
    await expect(tab.getByRole('heading', { level: 1, name: 'web-demo' })).toBeVisible();
  }
});
