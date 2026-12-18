import { Link } from 'react-router';
import { guestPath } from '../api/client';
import { useNodeHistory } from '../api/history';
import { useOverview } from '../api/live';
import type { Alert, External, Node, Overview, Storage } from '../api/types';
import { Area } from '../charts/Area';
import { Bars } from '../charts/Bars';
import { ChartCard } from '../charts/ChartCard';
import { bucket, series, traffic } from '../charts/points';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { Card, Loading, Ring } from '../ui';
import { COLORS } from '../ui/colors';
import { MachinesCard } from './Machines';

export function Home() {
  const { data } = useOverview();
  if (!data) return <Loading />;
  return (
    <>
      {data.nodes.map((node, i) => (
        <NodeSection key={node.name} node={node} data={data} alerts={i === 0 ? data.alerts : null} />
      ))}
      <div className="row">
        <MachinesCard data={data} className="wide" />
        {data.external && <ExternalCard external={data.external} />}
      </div>
    </>
  );
}

function NodeSection({ node, data, alerts }: { node: Node; data: Overview; alerts: Alert[] | null }) {
  const t = useT();
  const visible = node.online && node.mem_max > 0;
  const history = useNodeHistory(visible ? node.name : null);
  const storages = data.storages.filter((s) => s.node === node.name && s.active && s.total > 0);
  return (
    <>
      <header>
        <h1>{t('home.server', { name: node.name })}</h1>
        <p className="muted">
          {node.online
            ? node.uptime > 0 && t('home.uptime', { version: node.version, time: fmt.duration(node.uptime) })
            : t('home.offline')}
        </p>
      </header>
      <div className="row">
        <Card title={t('home.resources')} className="wide">
          {!visible && <p className="muted">{t(node.online ? 'home.no_metrics' : 'home.offline')}</p>}
          <div className="rings">
            {visible && (
              <>
                <Ring
                  label={t('metric.cpu')}
                  value={node.cpu}
                  text={fmt.percent(node.cpu)}
                  hint={t('metric.threads', { count: node.threads })}
                  color={COLORS.cpu}
                />
                <Used label={t('metric.memory')} used={node.mem} total={node.mem_max} color={COLORS.memory} />
              </>
            )}
            {storages.map((s: Storage) => (
              <Used key={s.name} label={s.name} used={s.used} total={s.total} color={COLORS.disk} />
            ))}
          </div>
        </Card>
        {alerts && <AlertsCard alerts={alerts} />}
      </div>
      {visible && (
        <div className="row">
          <ChartCard title={t('metric.cpu')} history={history}>
            {(samples) => (
              <Area points={series(samples, (s) => s.cpu)} color={COLORS.cpu} format={fmt.percent} label={t('metric.cpu')} />
            )}
          </ChartCard>
          <ChartCard title={t('metric.network')} history={history}>
            {(samples) => (
              <Bars points={bucket(series(samples, traffic), 48)} color={COLORS.network} format={fmt.rate} label={t('metric.network')} />
            )}
          </ChartCard>
        </div>
      )}
    </>
  );
}

export function Used({ label, used, total, color }: { label: string; used: number; total: number; color: string }) {
  const t = useT();
  return (
    <Ring
      label={label}
      value={used / total}
      text={fmt.percent(used / total)}
      hint={t('metric.used_of', { used: fmt.bytes(used), total: fmt.bytes(total) })}
      color={color}
    />
  );
}

const NETWORK_SCREENS = {
  'network.rule_missing': '/network/ports',
  'network.address_taken': '/network/ports',
  'network.address_outside_lan': '/network/ports',
  'network.vps_silent': '/network/vps',
  'network.tunnel_down': '/network/cloudflare',
  'network.legacy_running': '/network/takeover',
};

function AlertsCard({ alerts }: { alerts: Alert[] }) {
  const t = useT();
  const texts = (a: Alert): [string, string, string | null] => {
    const used = t('alert.used', { percent: fmt.percent(a.value) });
    const to = a.guest && `/machines/${guestPath(a.guest)}`;
    switch (a.code) {
      case 'guest.disk_high':
        return [t('alert.disk_high', { name: a.subject }), used, to];
      case 'storage.high':
        return [t('alert.storage_high', { name: a.subject }), used, null];
      case 'guest.should_run':
        return [t('alert.should_run', { name: a.subject }), t('alert.should_run_hint'), to];
      case 'migration.issues':
        return [t('alert.migration', { count: a.value ?? 0 }), t('alert.migration_hint'), '/network/takeover'];
      case 'network.rule_missing':
      case 'network.vps_silent':
      case 'network.tunnel_down':
      case 'network.address_taken':
      case 'network.address_outside_lan':
      case 'network.legacy_running': {
        const key = a.code.replace('network.', 'alert.');
        return [t(key, { name: a.subject }), t(`${key}_hint`), NETWORK_SCREENS[a.code]];
      }
      // Um aviso de uma versão mais nova ainda mostra de quem se trata.
      default:
        return [(a as Alert).subject, '', null];
    }
  };
  return (
    <Card title={t('home.alerts')} className="narrow">
      {alerts.length === 0 && <p className="muted">{t('home.no_alerts')}</p>}
      <ul className="list">
        {alerts.map((a) => {
          const [title, hint, to] = texts(a);
          return (
            <li key={`${a.code} ${a.guest ? guestPath(a.guest) : a.subject}`} className="list-line">
              <svg className="warn-icon" viewBox="0 0 24 24" aria-hidden="true">
                <path d="M12 4 3 20h18zM12 10v4M12 17h.01" />
              </svg>
              <div>
                {to ? <Link to={to}>{title}</Link> : title}
                <div className="muted">{hint}</div>
              </div>
            </li>
          );
        })}
      </ul>
    </Card>
  );
}

function ExternalCard({ external }: { external: External }) {
  const t = useT();
  const servers = new Map<string, Set<number>>();
  for (const rule of external.rules) {
    const name = rule.server ?? t('access.no_server');
    const ports = servers.get(name) ?? new Set();
    if (rule.enabled) ports.add(rule.port);
    servers.set(name, ports);
  }
  return (
    <Card title={t('home.external')} className="narrow">
      <ul className="list divided">
        {external.routes.length > 0 && (
          <li>
            <div className="strong">{'Cloudflare'}</div>
            <div className="muted">{t('access.routes', { count: external.routes.length })}</div>
          </li>
        )}
        {[...servers].map(([name, ports]) => (
          <li key={name}>
            <div className="strong">{name}</div>
            <div className="muted">
              {ports.size > 0
                ? t('access.ports', { count: ports.size, ports: fmt.list([...ports].sort((a, b) => a - b).map(String)) })
                : t('access.no_ports')}
            </div>
          </li>
        ))}
      </ul>
      {external.routes.length === 0 && servers.size === 0 && <p className="muted">{t('access.no_ports')}</p>}
    </Card>
  );
}
