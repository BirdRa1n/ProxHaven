import { type KeyboardEvent, type PointerEvent, useState } from 'react';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { areaPath, linePath, type Point, range, segments, WIDTH, xAt } from './points';

export interface Series {
  name: string;
  color: string;
  points: Point[];
}

interface Props {
  series: Series[];
  format: (value: number | null) => string;
  label: string;
  height?: number;
  /** Teto possível do valor, como 100% do processador: a escala não passa dele. */
  limit?: number;
  /** Preenche a área sob cada linha. */
  area?: boolean;
  /** Texto do início do eixo, como "24 h atrás". */
  since?: string;
  empty?: string;
  /** Horário de cada ponto; em períodos longos, com o dia. */
  timeFormat?: (timestamp: number) => string;
}

/** Topo da escala: um pouco acima do maior valor, arredondado para a grade ficar legível. */
function ceiling(max: number) {
  if (max <= 0) return 1;
  const target = max * 1.1;
  const step = 10 ** Math.floor(Math.log10(target)) / 2;
  return Math.ceil(target / step) * step;
}

/** Várias linhas no mesmo horário, com leitura de todas de uma vez. */
export function MultiLine({ series, format, label, height = 220, limit = Infinity, area = false, since, empty, timeFormat = fmt.time }: Props) {
  const t = useT();
  const [cursor, setCursor] = useState<number | null>(null);
  // As séries vêm do mesmo período; se uma for menor, alinha pelo fim, que é o agora.
  const count = Math.min(...series.map((s) => s.points.length));
  const aligned = series.map((s) => ({ ...s, points: s.points.slice(s.points.length - count) }));
  const all = aligned.flatMap((s) => s.points);
  if (count < 1 || all.every((p) => p.v == null)) {
    return (
      <p className="chart-empty" style={{ height }}>
        {empty ?? t('chart.empty')}
      </p>
    );
  }
  const max = Math.min(limit, ceiling(range(all)[1]));
  const last = count - 1;
  const active = cursor == null ? null : Math.min(cursor, last);
  const time = (i: number) => aligned[0]!.points[i]!.t;
  const describe = (i: number) =>
    `${timeFormat(time(i))}: ${fmt.list(aligned.map((s) => `${s.name} ${format(s.points[i]!.v)}`))}`;

  function onPointerMove(event: PointerEvent<HTMLDivElement>) {
    const box = event.currentTarget.getBoundingClientRect();
    const share = (event.clientX - box.left) / (box.width || 1);
    setCursor(Math.min(last, Math.max(0, Math.round(share * last))));
  }

  function onKeyDown(event: KeyboardEvent) {
    const from = active ?? last;
    const target = { ArrowLeft: from - 1, ArrowRight: from + 1, Home: 0, End: last }[event.key];
    if (target === undefined) return;
    event.preventDefault();
    setCursor(Math.min(last, Math.max(0, target)));
  }

  const x = active == null ? 0 : xAt(active, count);
  const share = (x / WIDTH) * 100;
  return (
    <div className="chart">
      <ul className="legend" aria-hidden="true">
        {aligned.map((s) => (
          <li key={s.name}>
            <span className="swatch" style={{ background: s.color }} />
            {s.name}
          </li>
        ))}
      </ul>
      <div className="multi">
        <div className="y-axis" aria-hidden="true" style={{ height }}>
          <span>{format(max)}</span>
          <span>{format(max / 2)}</span>
          {/* A base é sempre zero; escrevê-la confundiria com uma leitura. */}
          <span />
        </div>
        <div
          className="chart-plot"
          role="slider"
          tabIndex={0}
          aria-label={label}
          aria-valuemin={0}
          aria-valuemax={last}
          aria-valuenow={active ?? last}
          aria-valuetext={describe(active ?? last)}
          onPointerMove={onPointerMove}
          onPointerLeave={() => setCursor(null)}
          onFocus={() => setCursor((c) => c ?? last)}
          onBlur={() => setCursor(null)}
          onKeyDown={onKeyDown}
        >
          <svg viewBox={`0 0 ${WIDTH} ${height}`} height={height} preserveAspectRatio="none" aria-hidden="true">
            {[0, height / 4, height / 2, (height * 3) / 4, height].map((y) => (
              <line key={y} x1={0} x2={WIDTH} y1={y} y2={y} className="chart-grid" />
            ))}
            {area &&
              aligned.map((s) => (
                <path key={`${s.name} area`} className="area" d={areaPath(segments(s.points, 0, max, height), height)} fill={s.color} />
              ))}
            {aligned.map((s) => (
              <path
                key={s.name}
                data-line=""
                d={linePath(segments(s.points, 0, max, height))}
                fill="none"
                stroke={s.color}
                strokeWidth={2}
                strokeLinejoin="round"
                vectorEffect="non-scaling-stroke"
              />
            ))}
            {active != null && <line x1={x} x2={x} y1={0} y2={height} className="chart-cursor" />}
          </svg>
          {active != null && (
            <div className="tip" style={share > 55 ? { right: `${102 - share}%` } : { left: `${share + 2}%` }} aria-hidden="true">
              <p>{timeFormat(time(active))}</p>
              <ul>
                {aligned.map((s) => (
                  <li key={s.name}>
                    <span className="swatch" style={{ background: s.color }} />
                    <span>{s.name}</span>
                    <b>{format(s.points[active]!.v)}</b>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      </div>
      <div className="chart-axis">
        <span>{since ?? t('chart.ago')}</span>
        <span>{t('chart.now')}</span>
      </div>
      <details>
        <summary>{t('chart.table')}</summary>
        <div className="chart-data" tabIndex={0} role="group" aria-label={label}>
          <table>
            <thead>
              <tr>
                <th scope="col">{t('chart.time')}</th>
                {aligned.map((s) => (
                  <th key={s.name} scope="col" className="num">
                    {s.name}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {aligned[0]!.points.map((p, i) => (
                <tr key={p.t}>
                  <td>{timeFormat(p.t)}</td>
                  {aligned.map((s) => (
                    <td key={s.name} className="num">
                      {format(s.points[i]!.v)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>
    </div>
  );
}
