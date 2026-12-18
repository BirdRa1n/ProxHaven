import { linePath, type Point, range, segments, WIDTH } from './points';

/** Miniatura decorativa: o valor atual aparece ao lado, em texto. */
export function Spark({ points, color }: { points: Point[]; color: string }) {
  const path = linePath(segments(points, 0, range(points)[1] * 1.1, 26));
  return (
    <svg className="spark" viewBox={`0 0 ${WIDTH} 26`} preserveAspectRatio="none" aria-hidden="true">
      <path d={path} fill="none" stroke={color} strokeWidth={1.5} vectorEffect="non-scaling-stroke" />
    </svg>
  );
}
