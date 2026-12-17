import { useT } from '../i18n';
import { type ChartProps, linePath, range, segments, xAt } from './points';
import { Plot } from './Plot';

/** Linha com a escala ajustada aos dados. Sem preenchimento, porque não começa no zero. */
export function Line(props: ChartProps) {
  const t = useT();
  const { points, color, format } = props;
  const [low, high] = range(points);
  const margin = (high - low) * 0.1 || high * 0.05 || 1;
  const [min, max] = [Math.max(0, low - margin), high + margin];
  return (
    <Plot
      {...props}
      position={(i) => xAt(i, points.length)}
      note={t('chart.scale', { min: format(min), max: format(max) })}
    >
      <path data-line="" d={linePath(segments(points, min, max))} fill="none" stroke={color} strokeWidth={2} vectorEffect="non-scaling-stroke" />
    </Plot>
  );
}
