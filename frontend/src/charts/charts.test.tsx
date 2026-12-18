import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { fmt } from '../i18n/format';
import { Area } from './Area';
import { Bars } from './Bars';
import { Line } from './Line';

const at = (minute: number) => new Date(2026, 0, 1, 10, minute).getTime();
const points = [
  { t: at(0), v: 0.1 },
  { t: at(5), v: 0.2 },
  { t: at(10), v: null },
  { t: at(15), v: 0.4 },
  { t: at(20), v: 0.3 },
];
const props = { points, color: '#8B75F0', format: fmt.percent, label: 'Processador' };

const strokes = (container: HTMLElement) => container.querySelector('[data-line]')!.getAttribute('d')!.match(/M/g)!.length;

test('gap_breaks_the_line', () => {
  expect(strokes(render(<Area {...props} />).container)).toBe(2);
  expect(strokes(render(<Line {...props} />).container)).toBe(2);
});

test('hover_and_keyboard_show_value', () => {
  render(<Area {...props} />);
  const plot = screen.getByRole('slider', { name: 'Processador' });
  plot.getBoundingClientRect = () => ({ left: 0, width: 400 }) as DOMRect;
  fireEvent.pointerMove(plot, { clientX: 100 });
  expect(screen.getByText('20% às 10:05')).toBeTruthy();
  fireEvent.pointerLeave(plot);
  expect(screen.queryByText('20% às 10:05')).toBeNull();

  fireEvent.focus(plot);
  expect(plot.getAttribute('aria-valuetext')).toBe('30% às 10:20');
  fireEvent.keyDown(plot, { key: 'ArrowLeft' });
  fireEvent.keyDown(plot, { key: 'ArrowLeft' });
  expect(plot.getAttribute('aria-valuetext')).toBe('Sem dados às 10:10');
  fireEvent.keyDown(plot, { key: 'Home' });
  expect(plot.getAttribute('aria-valuetext')).toBe('10% às 10:00');
  fireEvent.keyDown(plot, { key: 'ArrowLeft' });
  expect(plot.getAttribute('aria-valuetext')).toBe('10% às 10:00');
});

test('chart_has_table_view', () => {
  for (const Chart of [Area, Line, Bars]) {
    const { unmount } = render(<Chart {...props} />);
    const rows = within(screen.getByRole('table', { hidden: true })).getAllByRole('row', { hidden: true }).slice(1);
    expect(rows.map((r) => r.textContent)).toEqual(['10:0010%', '10:0520%', '10:10–', '10:1540%', '10:2030%']);
    unmount();
  }
});

test('empty history is explained, not drawn as zero', () => {
  const { container } = render(<Area {...props} points={points.map((p) => ({ ...p, v: null }))} />);
  expect(screen.getByText('Sem dados nas últimas 24 h')).toBeTruthy();
  expect(container.querySelector('[data-line]')).toBeNull();
});

test('a single reading and a flat zero are still drawable', () => {
  for (const values of [[0.2], [0, 0]]) {
    const { container, unmount } = render(<Area {...props} points={values.map((v, i) => ({ t: at(i), v }))} />);
    expect(container.innerHTML).not.toMatch(/NaN|Infinity/);
    unmount();
  }
});

test('every chart states its scale', () => {
  for (const [Chart, scale] of [[Area, 'Escala: 0% a 44%'], [Bars, 'Escala: 0% a 40%'], [Line, 'Escala: 7% a 43%']] as const) {
    const { unmount } = render(<Chart {...props} />);
    expect(screen.getByText(scale)).toBeTruthy();
    unmount();
  }
});

test('steady memory still has a readable scale', () => {
  const steady = points.map((p, i) => ({ t: p.t, v: 2 ** 30 + i }));
  render(<Line {...props} points={steady} format={fmt.bytes} />);
  expect(screen.getByText('Escala: 973 MB a 1,1 GB')).toBeTruthy();
});
