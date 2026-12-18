import type { Page, Route } from '@playwright/test';
import type { NetOp, NetReply, NetworkView } from '../../frontend/src/api/network-types';

export { forward, network, takeover, vps } from '../../frontend/src/test/data';

type Answer = { status?: number; body: unknown } | undefined;

/**
 * A área de rede depende do auxiliar mexer em VPS, iptables e Cloudflare de verdade. Nos cenários,
 * o navegador responde `/api/network` com dados fictícios; o resto (entrada, sessão, máquinas)
 * continua passando pelo painel e pelo Proxmox simulado.
 */
export async function mockNetwork(page: Page, view: () => NetworkView, change: (op: NetOp) => Answer = () => undefined) {
  const ops: NetOp[] = [];
  await page.route('**/api/network', async (route: Route) => {
    const request = route.request();
    if (request.method() === 'GET') return route.fulfill({ json: view() });
    const op = (request.postDataJSON() as { op: NetOp }).op;
    if (op.op !== 'show_task') ops.push(op);
    const answer = change(op) ?? { body: { reply: 'view', view: view() } satisfies NetReply };
    return route.fulfill({ status: answer.status ?? 200, json: answer.body });
  });
  return ops;
}
