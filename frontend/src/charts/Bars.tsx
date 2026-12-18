import { type ChartProps, HEIGHT, range, WIDTH } from './points';
import { Plot } from './Plot';

/** Barras a partir do zero. */
export function Bars(props: ChartProps) {
  const { points, color } = props;
  const max = range(points)[1] || 1;
  const step = WIDTH / points.length;
  return (
    <Plot {...props} position={(i) => (i + 0.5) * step} scale={[0, max]}>
      {points.map((p, i) => {
        const height = p.v == null ? 0 : (p.v / max) * HEIGHT;
        return (
          height > 0 && (
            <rect key={p.t} x={(i + 0.15) * step} width={step * 0.7} y={HEIGHT - height} height={height} fill={color} />
          )
        );
      })}
    </Plot>
  );
}
