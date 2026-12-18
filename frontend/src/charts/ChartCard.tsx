import type { ReactNode } from 'react';
import type { History } from '../api/history';
import type { Sample } from '../api/types';
import { Card, Loading, Problem } from '../ui';

export function ChartCard({ title, history, children }: { title: string; history: History; children: (samples: Sample[]) => ReactNode }) {
  return (
    <Card title={title}>
      {history.samples ? children(history.samples) : history.error ? <Problem error={history.error} /> : <Loading />}
    </Card>
  );
}
