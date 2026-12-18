import { type KeyboardEvent, memo, type PointerEvent, type ReactNode, useState } from 'react';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { type ChartProps, HEIGHT, type Point, WIDTH } from './points';

interface Props extends ChartProps {
  /** Centro do ponto no eixo horizontal, de 0 a `WIDTH`. */
  position: (index: number) => number;
  scale: [number, number];
  children: ReactNode;
}

/** Moldura comum aos gráficos: leitura por mouse e teclado, horários e tabela. */
export function Plot({ points, format, label, position, scale, children }: Props) {
  const t = useT();
  const [cursor, setCursor] = useState<number | null>(null);
  const last = points.length - 1;

  if (points.every((p) => p.v == null)) {
    return (
      <p className="chart-empty" style={{ height: HEIGHT }}>
        {t('chart.empty')}
      </p>
    );
  }

  const describe = (p: Point) =>
    p.v == null
      ? t('chart.no_reading', { time: fmt.time(p.t) })
      : t('chart.reading', { value: format(p.v), time: fmt.time(p.t) });
  const active = cursor == null ? null : Math.min(cursor, last);

  function onPointerMove(event: PointerEvent<HTMLDivElement>) {
    const box = event.currentTarget.getBoundingClientRect();
    const x = ((event.clientX - box.left) / (box.width || 1)) * WIDTH;
    let nearest = 0;
    for (let i = 1; i <= last; i += 1) {
      if (Math.abs(position(i) - x) < Math.abs(position(nearest) - x)) nearest = i;
    }
    setCursor(nearest);
  }

  function onKeyDown(event: KeyboardEvent) {
    const from = active ?? last;
    const target = { ArrowLeft: from - 1, ArrowRight: from + 1, Home: 0, End: last }[event.key];
    if (target === undefined) return;
    event.preventDefault();
    setCursor(Math.min(last, Math.max(0, target)));
  }

  return (
    <div className="chart">
      <div
        className="chart-plot"
        role="slider"
        tabIndex={0}
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={last}
        aria-valuenow={active ?? last}
        aria-valuetext={describe(points[active ?? last]!)}
        onPointerMove={onPointerMove}
        onPointerLeave={() => setCursor(null)}
        onFocus={() => setCursor((c) => c ?? last)}
        onBlur={() => setCursor(null)}
        onKeyDown={onKeyDown}
      >
        <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} height={HEIGHT} preserveAspectRatio="none" aria-hidden="true">
          {[0, HEIGHT / 2, HEIGHT].map((y) => (
            <line key={y} x1={0} x2={WIDTH} y1={y} y2={y} className="chart-grid" />
          ))}
          {children}
          {active != null && (
            <line x1={position(active)} x2={position(active)} y1={0} y2={HEIGHT} className="chart-cursor" />
          )}
        </svg>
      </div>
      <div className="chart-axis">
        <span>{t('chart.ago')}</span>
        {active != null && (
          <span className="chart-reading" aria-hidden="true">
            {describe(points[active]!)}
          </span>
        )}
        <span>{t('chart.now')}</span>
      </div>
      <p className="chart-note">{t('chart.scale', { min: format(scale[0]), max: format(scale[1]) })}</p>
      <Table points={points} format={format} label={label} summary={t('chart.table')} time={t('chart.time')} value={t('chart.value')} />
    </div>
  );
}

const Table = memo(function Table({
  points,
  format,
  label,
  summary,
  time,
  value,
}: Pick<ChartProps, 'points' | 'format' | 'label'> & { summary: string; time: string; value: string }) {
  return (
    <details>
      <summary>{summary}</summary>
      <div className="chart-data" tabIndex={0} role="group" aria-label={label}>
        <table>
          <thead>
            <tr>
              <th scope="col">{time}</th>
              <th scope="col" className="num">
                {value}
              </th>
            </tr>
          </thead>
          <tbody>
            {points.map((p) => (
              <tr key={p.t}>
                <td>{fmt.time(p.t)}</td>
                <td className="num">{format(p.v)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </details>
  );
});
