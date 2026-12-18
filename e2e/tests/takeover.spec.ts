import { expect, login, test } from './base';
import { mockNetwork, network, takeover } from './network';

const VPS = { kind: 'vps', id: 1 } as const;
const now = () => Math.floor(Date.now() / 1000);

test('o endereço antigo da migração leva à troca', async ({ page, t }) => {
  await mockNetwork(page, () => network({ editable: false, takeover: takeover({ stage: { stage: 'idle' } }) }));
  await login(page, t, '/migration');
  await expect(page).toHaveURL(/\/network\/takeover$/);
  await expect(page.getByRole('heading', { level: 1, name: t('net.takeover') })).toBeVisible();
  await expect(page.getByRole('list', { name: t('net.switch.steps') })).toBeVisible();
});

test('a contagem sobrevive a recarregar e oferece manter ou voltar', async ({ page, t }) => {
  const until = now() + 120;
  const view = () =>
    network({
      editable: false,
      takeover: takeover({
        stage: { stage: 'stopped' },
        places: [{ place: VPS, name: 'vps-demo', state: { state: 'trying', until }, checks: [] }],
      }),
    });
  const ops = await mockNetwork(page, view);
  await login(page, t, '/network/takeover');
  const timer = page.getByRole('timer');
  await expect(timer).toHaveText(/^(1:[0-5]\d|2:00)$/);
  await page.reload();
  await expect(timer).toHaveText(/^(1:[0-5]\d|2:00)$/);
  await page.getByRole('button', { name: t('net.switch.keep') }).click();
  await expect.poll(() => ops.at(-1)).toEqual({ op: 'keep', place: VPS });
  await page.getByRole('button', { name: t('net.switch.give_back') }).click();
  await expect.poll(() => ops.at(-1)).toEqual({ op: 'give_back', place: VPS });
});
