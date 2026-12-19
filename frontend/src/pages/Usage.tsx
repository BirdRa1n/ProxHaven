import { useCallback } from 'react';
import { usePolled } from '../api/polled';
import { tools } from '../api/tools';
import type { Place } from '../api/tools-types';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { Badge, Card, Loading, Meter, Problem } from '../ui';
import { COLORS } from '../ui/colors';

const REFRESH_MS = 30_000;

/** Discos e interfaces de rede vistos de dentro do servidor ou do container. */
export function UsageCards({ place }: { place: Place }) {
  const t = useT();
  const { data, error, reload } = usePolled(
    useCallback((options) => tools.usage(place, options), [place]),
    REFRESH_MS,
  );
  const problem = error != null && <Problem error={error} onRetry={() => void reload()} />;
  if (!data) return problem || <Loading />;
  return (
    <>
      {problem}
      <div className="row">
        <Card title={t('usage.disks')} icon="server">
          <ul className="list">
            {data.disks.map((d) => {
              // Parte do disco é reservada ao sistema: o total útil é o usado mais o livre.
              const total = d.used + d.free;
              return (
                <li key={d.path}>
                  <div className="card-head storage-head">
                    <span>
                      <span className="mono">{d.path}</span> <span className="muted">{d.kind}</span>
                    </span>
                    <span className="muted">{t('metric.used_of', { used: fmt.bytes(d.used), total: fmt.bytes(total) })}</span>
                  </div>
                  <Meter value={total > 0 ? d.used / total : 0} color={COLORS.disk} />
                </li>
              );
            })}
          </ul>
        </Card>
        <Card title={t('usage.interfaces')} icon="network" aside={<span className="muted">{t('usage.since_boot')}</span>}>
          <ul className="list divided">
            {data.interfaces.map((i) => (
              <li key={i.name}>
                <div className="title-line">
                  <span className="mono strong">{i.name}</span>
                  <Badge on={i.up}>{t(i.up ? 'usage.up' : 'usage.down')}</Badge>
                </div>
                <p className="path">{i.addresses.length > 0 ? i.addresses.join(' · ') : t('usage.no_address')}</p>
                <p className="muted">{t('usage.traffic', { received: fmt.bytes(i.received), sent: fmt.bytes(i.sent) })}</p>
              </li>
            ))}
          </ul>
        </Card>
      </div>
    </>
  );
}
