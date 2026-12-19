import type { Sample } from '../api/types';

export interface Point {
  /** Milissegundos. */
  t: number;
  /** `null` quando o Proxmox não tem dados desse momento. */
  v: number | null;
}

export interface ChartProps {
  points: Point[];
  color: string;
  format: (value: number | null) => string;
  label: string;
}

export const series = (samples: Sample[], pick: (sample: Sample) => number | null): Point[] =>
  samples.map((s) => ({ t: s.time * 1000, v: pick(s) }));

/** Recebido mais enviado. */
export const traffic = (s: Sample) =>
  s.net_in == null && s.net_out == null ? null : (s.net_in ?? 0) + (s.net_out ?? 0);

/** Agrupa em até `count` médias. Um grupo sem nenhum dado continua sem dado. */
export function bucket(points: Point[], count: number): Point[] {
  const size = Math.max(1, Math.ceil(points.length / count));
  const groups: Point[] = [];
  for (let i = 0; i < points.length; i += size) {
    const group = points.slice(i, i + size);
    const values = group.flatMap((p) => (p.v == null ? [] : [p.v]));
    groups.push({ t: group[0]!.t, v: values.length ? values.reduce((a, b) => a + b, 0) / values.length : null });
  }
  return groups;
}

export function range(points: Point[]): [number, number] {
  const values = points.flatMap((p) => (p.v == null ? [] : [p.v]));
  return values.length ? [Math.min(...values), Math.max(...values)] : [0, 0];
}

export const WIDTH = 1000;
export const HEIGHT = 140;

export const xAt = (index: number, count: number) => (count > 1 ? (index / (count - 1)) * WIDTH : WIDTH / 2);

/** Trechos contínuos, separados onde falta dado. */
export function segments(points: Point[], min: number, max: number, height = HEIGHT): [number, number][][] {
  const span = max - min || 1;
  const parts: [number, number][][] = [];
  let open = false;
  points.forEach((p, i) => {
    if (p.v == null) {
      open = false;
      return;
    }
    if (!open) parts.push([]);
    open = true;
    parts.at(-1)!.push([xAt(i, points.length), height - ((p.v - min) / span) * height]);
  });
  return parts;
}

/** Área sob cada trecho, fechada na base. */
export const areaPath = (parts: [number, number][][], height = HEIGHT) =>
  parts
    .map((part) => {
      const [first, last] = [part[0]!, part.at(-1)!];
      return `${linePath([part])}L${last[0].toFixed(1)} ${height}L${first[0].toFixed(1)} ${height}Z`;
    })
    .join('');

export const linePath = (parts: [number, number][][]) =>
  parts
    .map((part) => {
      const path = part.map(([x, y], i) => `${i ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`).join('');
      // Um ponto isolado vira um traço curto, para não sumir.
      return part.length === 1 ? `${path}h2` : path;
    })
    .join('');
