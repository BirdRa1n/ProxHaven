import { areaPath, type ChartProps, linePath, range, segments, xAt } from './points';
import { Plot } from './Plot';

/** Área a partir do zero. */
export function Area(props: ChartProps) {
  const { points, color } = props;
  const max = range(points)[1] * 1.1;
  const parts = segments(points, 0, max);
  const fill = areaPath(parts);
  return (
    <Plot {...props} position={(i) => xAt(i, points.length)} scale={[0, max]}>
      <path d={fill} fill={color} opacity={0.18} />
      <path data-line="" d={linePath(parts)} fill="none" stroke={color} strokeWidth={2} vectorEffect="non-scaling-stroke" />
    </Plot>
  );
}
