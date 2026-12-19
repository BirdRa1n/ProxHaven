import type { Page } from '@playwright/test';
import { docker, hostNet, usage } from '../../frontend/src/test/tools-data';

/** Pasta que o serviço de arquivos dos cenários pode usar. */
export const area = process.env.PROXHAVEN_E2E_AREA!;

/** Docker, uso e rede do servidor dependem de um Proxmox de verdade: aqui o navegador responde por eles. */
export async function mockTools(page: Page) {
  await page.route('**/api/usage/*', (route) => route.fulfill({ json: usage() }));
  await page.route('**/api/host-network', (route) => route.fulfill({ json: hostNet() }));
  await page.route('**/api/docker/*', (route) => {
    const { op } = route.request().postDataJSON() as { op: string };
    const replies: Record<string, unknown> = { show: { type: 'overview', ...docker() }, stats: { type: 'stats', containers: [] }, progress: { type: 'progress', pull: null } };
    return route.fulfill({ json: replies[op] ?? { type: 'done' } });
  });
}
