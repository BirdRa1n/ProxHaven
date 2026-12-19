import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, test } from 'vitest';
import type { TaskEntry } from '../api/types';
import { guestRow, overview } from '../test/data';
import { openApp } from '../test/render';

const START = new Date(2026, 0, 1, 10, 30).getTime() / 1000;

function task(over: Partial<TaskEntry>): TaskEntry {
  return { id: 'UPID:pve:1:2:3:qmstart:201:admin@pve:', type: 'qmstart', target: '201', user: 'admin@pve', start: START, end: null, running: true, ok: null, message: null, ...over };
}

const RUNNING = task({});
const FAILED = task({ id: 'UPID:pve:4:5:6:vzdump::root@pam:', type: 'vzdump', target: null, user: 'root@pam', start: START - 600, end: START - 540, running: false, ok: false });
const logOf = (t: TaskEntry, start = 0) => `GET /api/tasks/${encodeURIComponent(t.id)}/log?start=${start}`;

test('terminal follows the running task and opens another on click', async () => {
  await openApp('/', {
    routes: {
      'GET /api/nodes/pve/tasks': () => ({ body: [RUNNING, FAILED] }),
      [logOf(RUNNING)]: () => ({ body: [{ n: 1, t: 'starting web-demo' }] }),
      [logOf(RUNNING, 1)]: () => ({ body: [] }),
      [logOf(FAILED)]: () => ({ body: [{ n: 1, t: 'INFO: starting backup' }, { n: 2, t: 'TASK ERROR: no space left' }] }),
    },
  });
  const card = within(await screen.findByRole('region', { name: 'Tarefas' }));
  const running = await card.findByRole('button', { name: /Ligar · web-demo/ });
  expect(running.getAttribute('aria-pressed')).toBe('true');
  expect(running.textContent).toContain('rodando');
  expect(await card.findByText('starting web-demo')).toBeTruthy();
  expect(card.getByRole('log', { name: 'Registro: Ligar · web-demo' })).toBeTruthy();

  const failed = card.getByRole('button', { name: /Cópia de segurança/ });
  expect(failed.textContent).toContain('falhou');
  expect(failed.textContent).toContain('1 min');
  await userEvent.click(failed);
  expect(failed.getAttribute('aria-pressed')).toBe('true');
  expect((await card.findByText('TASK ERROR: no space left')).className).toBe('error');
});

test('terminal says when there is nothing to show', async () => {
  await openApp('/', { routes: { 'GET /api/nodes/pve/tasks': () => ({ body: [] }) } });
  expect(await screen.findByText('Nenhuma tarefa recente.')).toBeTruthy();
});

test('terminal says when tasks cannot be read', async () => {
  await openApp('/', { routes: { 'GET /api/nodes/pve/tasks': () => ({ status: 403, body: { code: 'pve.forbidden' } }) } });
  expect(await screen.findByText('Não foi possível ler as tarefas.')).toBeTruthy();
});

test('machines table sorts by the chosen column', async () => {
  const guests = [
    guestRow({ vmid: 201, name: 'beta', cpu: 0.05 }),
    guestRow({ vmid: 202, name: 'alfa', cpu: 0.9 }),
    guestRow({ vmid: 203, name: 'gama', running: false, cpu: 0 }),
  ];
  await openApp('/machines', { data: overview({ guests }) });
  const names = () => screen.getAllByRole('row').slice(1).map((r) => within(r).getByRole('link').textContent);
  expect(await screen.findAllByRole('row')).toBeTruthy();
  expect(names()).toEqual(['beta', 'alfa', 'gama']);

  const cpu = screen.getByRole('columnheader', { name: 'CPU' });
  await userEvent.click(within(cpu).getByRole('button'));
  expect(cpu.getAttribute('aria-sort')).toBe('descending');
  expect(names()).toEqual(['alfa', 'beta', 'gama']);
  await userEvent.click(within(cpu).getByRole('button'));
  expect(cpu.getAttribute('aria-sort')).toBe('ascending');
  expect(names()).toEqual(['gama', 'beta', 'alfa']);

  const name = screen.getByRole('columnheader', { name: 'Nome' });
  await userEvent.click(within(name).getByRole('button'));
  expect(name.getAttribute('aria-sort')).toBe('ascending');
  expect(cpu.getAttribute('aria-sort')).toBeNull();
  expect(names()).toEqual(['alfa', 'beta', 'gama']);
});

test('dashboard shows indicators and the processor of each running machine', async () => {
  await openApp('/');
  const kpi = (await screen.findByText('Máquinas ligadas')).closest('.kpi')!;
  expect(kpi.textContent).toContain('1/ 2');
  expect(kpi.textContent).toContain('1 desligada');
  const chart = await screen.findByRole('slider', { name: 'Processador por máquina, Últimas 24 h' });
  // Só web-demo está ligada; o leitor de tela ouve o valor de cada linha.
  expect(chart.getAttribute('aria-valuetext')).toMatch(/web-demo 40%/);
});
