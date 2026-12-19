import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { expect, login, loginRoot, test } from './base';
import { area } from './tools';

test('envia, edita, baixa e apaga um arquivo do servidor', async ({ page, t }, info) => {
  const dir = `${area}/${info.project.name.replace(' ', '-')}`;
  mkdirSync(dir);
  await loginRoot(page, t, `/server/files?path=${encodeURIComponent(dir)}`);
  await expect(page.getByText(t('files.empty'))).toBeVisible();

  // Maior que uma parte, com acento no nome e conteúdo que denuncia uma parte trocada.
  const bytes = Buffer.alloc(5 * 1024 * 1024, (_: unknown) => 0).map((_, i) => i % 251);
  await page.locator('input[type=file]').setInputFiles({ name: 'cópia.bin', mimeType: 'application/octet-stream', buffer: bytes });
  await expect(page.getByText(t('files.upload_state.done'), { exact: true })).toBeVisible();
  expect(readFileSync(`${dir}/cópia.bin`).equals(bytes)).toBe(true);

  await page.getByRole('button', { name: t('files.actions_of', { name: 'cópia.bin' }) }).click();
  const waiting = page.waitForEvent('download');
  await page.getByRole('button', { name: t('files.download') }).click();
  const download = await waiting;
  expect(download.suggestedFilename()).toBe('cópia.bin');
  expect(readFileSync(await download.path()).equals(bytes)).toBe(true);
  await page.getByRole('button', { name: t('files.to_trash') }).click();
  await expect(page.getByRole('button', { name: 'cópia.bin', exact: true })).toHaveCount(0);

  await page.getByRole('button', { name: t('files.new_file') }).click();
  await page.getByLabel(t('files.name')).fill('notas.txt');
  await page.getByRole('button', { name: t('files.create') }).click();
  await page.getByLabel(t('files.content_of', { name: 'notas.txt' })).fill('olá\nmundo\n');
  await page.getByRole('button', { name: t('app.save') }).click();
  await expect(page.getByText(t('files.saved'))).toBeVisible();
  expect(readFileSync(`${dir}/notas.txt`, 'utf8')).toBe('olá\nmundo\n');

  // Outra pessoa muda o arquivo: salvar por cima exige escolher.
  writeFileSync(`${dir}/notas.txt`, 'de outra pessoa\n');
  await page.getByLabel(t('files.content_of', { name: 'notas.txt' })).fill('meu\n');
  await page.getByRole('button', { name: t('app.save') }).click();
  await expect(page.getByRole('alert')).toContainText(t('errors.files.changed'));
  expect(readFileSync(`${dir}/notas.txt`, 'utf8')).toBe('de outra pessoa\n');
});

test('digita no terminal do servidor', async ({ page, t }) => {
  await loginRoot(page, t, '/server/terminal');
  await expect(page.getByText(t('console.connected'))).toBeVisible();
  await page.keyboard.type('ls');
  await expect(page.locator('.xterm-rows')).toContainText('0:1:l0:1:s');
});

test('sem segundo fator, explica como cadastrar', async ({ page, t }) => {
  await login(page, t, '/machines/pve/lxc/201/files');
  const dialog = page.getByRole('dialog', { name: t('lock.title') });
  await dialog.getByLabel(t('lock.password', { user: 'admin@pve' })).fill('senha-de-teste');
  await dialog.getByLabel(t('login.code')).fill('123456');
  await dialog.getByRole('button', { name: t('lock.submit') }).click();
  await expect(dialog.getByText(t('lock.step.open'))).toBeVisible();
});
