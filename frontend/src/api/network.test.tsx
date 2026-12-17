import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { network } from '../test/data';
import { mockApi } from '../test/server';
import { serverNow } from './client';
import { useNetwork } from './network';

const GET = 'GET /api/network';
const POST = 'POST /api/network';
const visible = (state: 'visible' | 'hidden') => {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(state);
  document.dispatchEvent(new Event('visibilitychange'));
};

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
});
afterEach(() => {
  vi.useRealTimers();
});

async function open(routes: Parameters<typeof mockApi>[0]) {
  const calls = mockApi(routes);
  const hook = renderHook(() => useNetwork());
  await waitFor(() => expect(hook.result.current.view ?? hook.result.current.error).toBeTruthy());
  return { calls, hook };
}
const pass = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

test('refreshes every 10 seconds in the background while visible', async () => {
  let revision = 1;
  const { calls, hook } = await open({ [GET]: () => ({ body: network({ revision: revision++ }) }) });
  expect(calls[0]!.headers.get('x-proxhaven-background')).toBeNull();
  await pass(10_000);
  expect(calls.length).toBe(2);
  expect(calls[1]!.headers.get('x-proxhaven-background')).toBe('1');
  expect(hook.result.current.view?.revision).toBe(2);

  act(() => visible('hidden'));
  await pass(60_000);
  expect(calls.length).toBe(2);
  act(() => visible('visible'));
  await waitFor(() => expect(calls.length).toBe(3));
});

test('a failed refresh keeps the last view and reports the error', async () => {
  let online = true;
  const { hook } = await open({ [GET]: () => (online ? { body: network() } : { status: 500, body: { code: 'internal' } }) });
  online = false;
  await pass(10_000);
  expect(hook.result.current.view?.revision).toBe(7);
  expect(hook.result.current.error).toMatchObject({ code: 'internal' });
});

test('changes send the current revision and use the returned view', async () => {
  const { calls, hook } = await open({
    [GET]: () => ({ body: network({ revision: 4 }) }),
    [POST]: () => ({ body: { reply: 'view', view: network({ revision: 5 }) } }),
  });
  await act(() => hook.result.current.change({ op: 'inspect' }));
  expect(calls.at(-1)?.body).toEqual({ revision: 4, op: { op: 'inspect' } });
  expect(hook.result.current.view?.revision).toBe(5);
});

test('a stale change reloads before reporting the refusal', async () => {
  let revision = 4;
  const { hook } = await open({
    [GET]: () => ({ body: network({ revision }) }),
    [POST]: () => ({ status: 409, body: { code: 'network.stale' } }),
  });
  revision = 9;
  let refused: unknown;
  await act(() => hook.result.current.change({ op: 'inspect' }).catch((error: unknown) => (refused = error)));
  expect(refused).toMatchObject({ code: 'network.stale' });
  expect(hook.result.current.view?.revision).toBe(9);
});

test('changes made in a row wait for each other', async () => {
  let revision = 4;
  const { calls, hook } = await open({
    [GET]: () => ({ body: network({ revision }) }),
    [POST]: () => ({ body: { reply: 'view', view: network({ revision: ++revision }) } }),
  });
  await act(async () => {
    const { change } = hook.result.current;
    await Promise.all([change({ op: 'back_up' }), change({ op: 'stop_legacy' })]);
  });
  expect(calls.slice(1).map((c) => (c.body as { revision: number }).revision)).toEqual([4, 5]);
});

test('a slow refresh never replaces a newer change', async () => {
  let release = () => {};
  let slow = false;
  const { hook } = await open({
    [GET]: () =>
      slow
        ? new Promise((resolve) => {
            release = () => resolve({ body: network({ revision: 4 }) });
          })
        : { body: network({ revision: 4 }) },
    [POST]: () => ({ body: { reply: 'view', view: network({ revision: 5 }) } }),
  });
  slow = true;
  await pass(10_000);
  await act(() => hook.result.current.change({ op: 'inspect' }));
  await act(async () => release());
  await pass(10);
  expect(hook.result.current.view?.revision).toBe(5);
});

test('server clock is used even when the computer clock is wrong', async () => {
  const date = new Date(Date.now() + 5 * 60_000).toUTCString();
  await open({ [GET]: () => ({ body: network(), headers: { date } }) });
  expect(Math.abs(serverNow() - Date.parse(date))).toBeLessThan(2000);
});
