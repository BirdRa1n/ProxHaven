import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, test, vi } from 'vitest';
import type { Finding, NetOp, PlaceView, Stage, TakeoverView } from '../../api/network-types';
import { LANGUAGES, setLanguage } from '../../i18n';
import { forward, network, takeover } from '../../test/data';
import { networkRoutes, openApp, opsOf } from '../../test/render';

const DAY = 86400;
const now = () => Math.floor(Date.now() / 1000);
const click = async (name: string | RegExp) => userEvent.click(await screen.findByRole('button', { name }));
const inDialog = () => within(document.querySelector('dialog[open]') as HTMLElement);

type Change = (op: NetOp) => { status?: number; body: unknown } | undefined;
const open = (over: Partial<TakeoverView>, change?: Change, path = '/network/takeover') => {
  const view = () => network({ editable: over.stage?.stage === 'done', takeover: takeover(over) });
  return openApp(path, { routes: networkRoutes(view, (op) => change?.(op) ?? { body: { reply: 'view', view: view() } }) });
};
const place = (over: Partial<PlaceView> = {}): PlaceView => ({
  place: { kind: 'vps', id: 1 }, name: 'vps-demo', state: { state: 'legacy' }, checks: [], ...over,
});
const host = (over: Partial<PlaceView> = {}) => place({ place: { kind: 'host' }, name: 'pve', ...over });
const finding = (over: Partial<Finding> = {}): Finding => ({
  id: 'f1', what: { code: 'different_target', port: 8010, protocol: 'tcp', registered: '192.0.2.5', active: '192.0.2.9' },
  place: { kind: 'vps', id: 1 }, line: '-A PREROUTING -p tcp --dport 8010 -j DNAT --to-destination 192.0.2.9:8010',
  choices: ['leave', 'import', 'remove_later'], choice: 'leave', ...over,
});

afterEach(() => {
  vi.useRealTimers();
});

test('old migration address leads to the takeover', async () => {
  await open({ stage: { stage: 'idle' } }, undefined, '/migration');
  await screen.findByRole('heading', { level: 1, name: 'Troca do WG Manager' });
  expect(location.pathname).toBe('/network/takeover');
  expect(screen.queryByRole('link', { name: 'Migração' })).toBeNull();
});

test.each<[Stage['stage'], string, NetOp['op']]>([
  ['idle', 'Conferir', 'inspect'],
  ['inspected', 'Guardar cópias', 'back_up'],
  ['backed_up', 'Parar o WG Manager', 'stop_legacy'],
  ['stopped', 'Assumir vps-demo', 'take'],
])('stage %s offers only its own step', async (stage, button, op) => {
  const calls = await open({ stage: { stage } as Stage, places: [place(), host()] });
  const current = (await screen.findByRole('button', { name: button })).closest('[aria-current]')! as HTMLElement;
  expect(current.getAttribute('aria-current')).toBe('step');
  expect(within(current).getByText(/O que muda/)).toBeTruthy();
  for (const other of ['Guardar cópias', 'Parar o WG Manager', 'Assumir vps-demo', 'Assumir pve'].filter((b) => b !== button)) {
    expect(screen.queryByRole('button', { name: other })).toBeNull();
  }
  await click(button);
  if (stage === 'backed_up') await userEvent.click(inDialog().getByRole('button', { name: button }));
  await waitFor(() => expect(opsOf(calls)[0]?.op.op).toBe(op));
});

test('findings show the exact line and send the choice', async () => {
  const over: Partial<TakeoverView> = { stage: { stage: 'inspected' }, findings: [finding()] };
  const calls = await open(over, (op) => {
    if (op.op === 'decide') over.findings = [finding({ choice: op.choice })];
    return undefined;
  });
  expect(await screen.findByText(finding().line!)).toBeTruthy();
  const group = within(screen.getByRole('group', { name: /Porta 8010.*192\.0\.2\.5.*192\.0\.2\.9/ }));
  expect(group.getAllByRole('radio').length).toBe(3);
  expect((group.getByRole('radio', { name: /^Deixar como está/ }) as HTMLInputElement).checked).toBe(true);
  await userEvent.click(group.getByRole('radio', { name: /^Remover depois/ }));
  expect((group.getByRole('radio', { name: /^Remover depois/ }) as HTMLInputElement).checked).toBe(true);
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'decide', finding: 'f1', choice: 'remove_later' }));
});

test('every kind of finding is explained in all languages', async () => {
  const kinds: Finding['what'][] = [
    { code: 'disabled_but_active', port: 1, protocol: 'tcp' },
    { code: 'not_registered', port: 2, protocol: 'udp', target: 'a' },
    { code: 'different_target', port: 3, protocol: 'both', registered: 'b', active: 'c' },
    { code: 'hidden_old_rule', port: 4, protocol: 'tcp', target: 'd' },
    { code: 'never_connected_peer', address: 'e' },
    { code: 'unknown_tunnel', tunnel: 'f' },
    { code: 'tunnel_without_guest', name: 'g' },
    { code: 'route_without_tunnel', host: 'h' },
    { code: 'unknown_target', port: 5, target: 'i' },
    { code: 'sites_not_supported', count: 2 },
  ];
  const findings = kinds.map((what, i) => finding({ id: String(i), what, choices: ['leave', 'import', 'remove_later', 'accept'] }));
  await open({ stage: { stage: 'inspected' }, findings });
  await screen.findByRole('button', { name: 'Guardar cópias' });
  for (const language of LANGUAGES) {
    act(() => setLanguage(language));
    expect(screen.getAllByRole('group').length).toBeGreaterThanOrEqual(kinds.length);
    expect(document.querySelector('main')!.textContent, language).not.toMatch(/net\.|{{/);
  }
});

test('sites must be accepted before continuing', async () => {
  const sites = finding({ what: { code: 'sites_not_supported', count: 2 }, line: null, choices: ['leave', 'accept'] });
  await open({ stage: { stage: 'inspected' }, findings: [sites] });
  expect(((await screen.findByRole('button', { name: 'Guardar cópias' })) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getByText(/aceite o aviso sobre os sites/)).toBeTruthy();
});

const trying = (seconds: number, checks: PlaceView['checks'] = []): Partial<TakeoverView> => ({
  stage: { stage: 'stopped' },
  places: [place({ state: { state: 'trying', until: now() + seconds }, checks }), host()],
});

test('countdown offers to keep or go back now', async () => {
  const calls = await open(trying(100));
  expect((await screen.findByRole('timer')).textContent).toMatch(/^1:(39|40)$/);
  expect(screen.queryByRole('button', { name: /Assumir/ })).toBeNull();
  await click('Manter');
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'keep', place: { kind: 'vps', id: 1 } }));
  await click('Voltar agora');
  await waitFor(() => expect(opsOf(calls)[1]?.op).toEqual({ op: 'give_back', place: { kind: 'vps', id: 1 } }));
});

test('the countdown comes before the list of steps', async () => {
  await open(trying(100));
  const timer = await screen.findByRole('timer');
  const steps = screen.getByRole('list', { name: 'Etapas da troca' });
  expect(timer.compareDocumentPosition(steps) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

test('countdown keeps the right time after reloading and with a wrong computer clock', async () => {
  const ahead = 600;
  const view = network({ editable: false, takeover: takeover(trying(ahead + 42)) });
  const date = new Date(Date.now() + ahead * 1000).toUTCString();
  await openApp('/network/takeover', { routes: { 'GET /api/network': () => ({ body: view, headers: { date } }) } });
  expect((await screen.findByRole('timer')).textContent).toMatch(/^0:4[123]$/);
});

test('countdown is announced only at 60, 30 and 10 seconds', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ['setInterval', 'clearInterval', 'Date'] });
  await open(trying(65));
  await screen.findByRole('timer');
  const heading = screen.getByRole('heading', { name: /vps-demo está em teste/ });
  expect(document.activeElement).toBe(heading);
  const announced: string[] = [];
  const region = document.querySelector('[data-countdown]')!;
  expect(region.getAttribute('aria-live')).toBe('assertive');
  expect(region.textContent).toBe('');
  new MutationObserver(() => announced.push(region.textContent!)).observe(region, { childList: true, characterData: true, subtree: true });
  for (let second = 1; second <= 64; second++) await act(() => vi.advanceTimersByTimeAsync(1000));
  expect(announced).toEqual(['Faltam 60 segundos', 'Faltam 30 segundos', 'Faltam 10 segundos']);
});

test('when the time ends the screen says it is going back by itself', async () => {
  await open(trying(-5));
  expect(await screen.findByText(/está voltando sozinha ao WG Manager/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'Manter' })).toBeNull();
});

test('a place that went back by itself explains why and can be tried again', async () => {
  const calls = await open({
    stage: { stage: 'stopped' },
    places: [place({ state: { state: 'rolled_back', reason: 'expired' } }), host()],
  });
  expect(await screen.findByText(/Ninguém confirmou a tempo/)).toBeTruthy();
  await click('Tentar vps-demo de novo');
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'take', place: { kind: 'vps', id: 1 } }));
});

test('checks tell real failures from services that were already down', async () => {
  const view = network({
    editable: false,
    forwards: [forward({ id: 1, port: 1001 }), forward({ id: 2, port: 1002 }), forward({ id: 3, port: 1003 }), forward({ id: 4, port: 1004 })],
    takeover: takeover(
      trying(90, [
        { forward: 1, before: 'open', after: 'open' },
        { forward: 2, before: 'closed', after: 'closed' },
        { forward: 3, before: 'open', after: 'closed' },
        { forward: 4, before: 'not_testable', after: 'not_testable' },
      ]),
    ),
  });
  await openApp('/network/takeover', { routes: networkRoutes(view) });
  const row = async (port: number) => (await screen.findByText(new RegExp(`^${port} `))).closest('li')!.textContent;
  expect(await row(1001)).toContain('Continua respondendo');
  expect(await row(1002)).toContain('Já não respondia antes');
  expect(await row(1003)).toContain('Parou de responder');
  expect(await row(1004)).toContain('confira você');
});

test('places are taken one at a time, in order', async () => {
  await open({ stage: { stage: 'stopped' }, places: [place({ state: { state: 'taken' } }), host()] });
  expect(await screen.findByRole('button', { name: 'Assumir pve' })).toBeTruthy();
  expect(screen.queryByRole('button', { name: /vps-demo/ })).toBeNull();
});

test('going back lists the lost changes and the deadline', async () => {
  const until = now() + 12 * DAY;
  const calls = await open({ stage: { stage: 'done', undo_until: until }, changes_since: ['Porta 9443 aberta'] });
  const date = new Intl.DateTimeFormat('pt-BR', { dateStyle: 'long' }).format(until * 1000);
  expect(await screen.findByText(new RegExp(date))).toBeTruthy();
  await click('Voltar ao WG Manager');
  expect(inDialog().getByText('Porta 9443 aberta')).toBeTruthy();
  expect(inDialog().getByText(/Túneis e endereços criados no Cloudflare continuam/)).toBeTruthy();
  await userEvent.click(inDialog().getByRole('button', { name: 'Voltar ao WG Manager' }));
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'undo_takeover' }));
});

test('after the deadline only the cleanup is offered', async () => {
  const calls = await open({ stage: { stage: 'done', undo_until: now() - 10 } });
  await click('Limpar o que sobrou');
  expect(screen.queryByRole('button', { name: 'Voltar ao WG Manager' })).toBeNull();
  await userEvent.click(inDialog().getByRole('button', { name: 'Limpar' }));
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'clean_up' }));
});

test('removing leftovers shows the exact lines and only the marked ones', async () => {
  const findings = [finding({ choice: 'remove_later' }), finding({ id: 'f2', line: '-A OUTRA', choice: 'leave' })];
  const calls = await open({ stage: { stage: 'done', undo_until: now() + DAY }, findings });
  await click('Remover sobras');
  expect(inDialog().getByText(finding().line!)).toBeTruthy();
  expect(inDialog().queryByText('-A OUTRA')).toBeNull();
  await userEvent.click(inDialog().getByRole('button', { name: 'Remover sobras' }));
  await waitFor(() => expect(opsOf(calls)[0]?.op).toEqual({ op: 'remove_leftovers', findings: ['f1'] }));
});

test.each<[Stage['stage'], RegExp]>([
  ['not_needed', /WG Manager não está instalado/],
  ['undone', /WG Manager voltou a cuidar da rede/],
])('stage %s is explained', async (stage, text) => {
  await open({ stage: { stage } as Stage });
  expect(await screen.findByText(text)).toBeTruthy();
});
