import type { ReactNode } from 'react';
import type { History } from '../api/history';
import type { Sample } from '../api/types';
import { Card, type IconName, Loading, Problem } from '../ui';

export function ChartCard({ title, icon, history, children }: { title: string; icon?: IconName; history: History; children: (samples: Sample[]) => ReactNode }) {
  return (
    <Card title={title} icon={icon}>
      {history.samples ? children(history.samples) : history.error ? <Problem error={history.error} /> : <Loading />}
    </Card>
  );
}
