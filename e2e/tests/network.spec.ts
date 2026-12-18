import { expect, login, test } from './base';
import { forward, mockNetwork, network } from './network';

test('abre uma porta e mantém o formulário quando a porta está ocupada', async ({ page, t }) => {
  let busy = true;
  const ops = await mockNetwork(page, () => network(), () =>
    busy ? { status: 409, body: { code: 'network.port_in_use', detail: 'nginx' } } : undefined,
  );
  await login(page, t);
  await page.getByRole('link', { name: t('nav.network') }).click();
  await expect(page.getByRole('heading', { level: 1, name: t('net.ports') })).toBeVisible();
  await expect(page.getByRole('button', { name: t('net.port.edit_named', { port: 8080 }) })).toBeVisible();

  await page.getByRole('button', { name: t('net.port.add') }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel(t('net.machine'), { exact: true }).selectOption({ label: 'web-demo' });
  await dialog.getByLabel(t('net.port.public_port'), { exact: true }).fill('8443');
  await dialog.getByRole('button', { name: t('net.port.submit') }).click();
  await expect(dialog.getByRole('alert')).toContainText(t('errors.network.port_in_use'));
  await expect(dialog.getByRole('alert')).toContainText(t('errors.detail.network.port_in_use', { detail: 'nginx' }));
  await expect(dialog.getByLabel(t('net.port.public_port'), { exact: true })).toHaveValue('8443');

  busy = false;
  await dialog.getByLabel(t('net.port.public_port'), { exact: true }).fill('8444');
  await dialog.getByRole('button', { name: t('net.port.submit') }).click();
  await expect(dialog).toHaveCount(0);
  expect(ops.at(-1)).toMatchObject({ op: 'save_forward', forward: { port: 8444, target: { kind: 'guest', vmid: 201 } } });
});

test('a configuração de um aparelho novo aparece uma vez só', async ({ page, t }) => {
  const view = network();
  await mockNetwork(page, () => view, (op) =>
    op.op === 'add_device' ? { body: { reply: 'device', text: '[Interface]\nPrivateKey = ficticia', view } } : undefined,
  );
  await login(page, t, '/network/vps/1');
  await page.getByRole('button', { name: t('net.peer.add_device') }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel(t('net.peer.device_name')).fill('tablet');
  await dialog.getByRole('button', { name: t('net.server.submit') }).click();
  await expect(page.getByText(t('net.peer.config_once'))).toBeVisible();
  await expect(page.getByText('PrivateKey = ficticia')).toBeVisible();
  await page.getByRole('button', { name: t('net.peer.config_done') }).click();
  await expect(page.getByText('PrivateKey = ficticia')).toHaveCount(0);
});

test('antes da troca a rede só pode ser consultada', async ({ page, t }) => {
  await mockNetwork(page, () => network({ editable: false, forwards: [forward()] }));
  await login(page, t, '/network/ports');
  await expect(page.getByText(t('net.read_only'))).toBeVisible();
  await expect(page.getByRole('button', { name: t('net.port.add') })).toHaveCount(0);
  await page.getByRole('link', { name: t('net.read_only_link') }).click();
  await expect(page).toHaveURL(/\/network\/takeover$/);
});
