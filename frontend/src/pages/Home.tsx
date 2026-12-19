import type { CSSProperties } from 'react';
import { Link } from 'react-router';
import { guestPath } from '../api/client';
import { useGuestHistories, useNodeHistory } from '../api/history';
import { useOverview } from '../api/live';
import { useSession } from '../api/session';
import type { Alert, External, GuestRow, Node, Overview, Sample, Storage } from '../api/types';
import { Bars } from '../charts/Bars';
import { ChartCard } from '../charts/ChartCard';
import { MultiLine, type Series } from '../charts/MultiLine';
import { bucket, series, traffic } from '../charts/points';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { Card, Loading } from '../ui';
import { COLORS } from '../ui/colors';
import { MachinesCard } from './Machines';
import { TaskTerminal } from './Tasks';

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

/** Saudação pela hora local de quem usa o painel. */
function greeting(hour: number) {
  return hour < 5 ? 'evening' : hour < 12 ? 'morning' : hour < 18 ? 'afternoon' : 'evening';
}

const average = (values: (number | null)[]) => {
  const known = values.filter((v): v is number => v != null);
  return known.length ? known.reduce((a, b) => a + b, 0) / known.length : null;
};

function NodeSection({ node, data, alerts }: { node: Node; data: Overview; alerts: Alert[] | null }) {
  const t = useT();
  const { me } = useSession();
  const visible = node.online && node.mem_max > 0;
  const history = useNodeHistory(visible ? node.name : null);
  const storages = data.storages.filter((s) => s.node === node.name && s.active && s.total > 0);
  const guests = data.guests.filter((g) => g.node === node.name);
  return (
    <>
      <header className="page-head">
        <div>
          {alerts && (
            <p className="greeting">
              {`${t(`home.greeting.${greeting(new Date().getHours())}`)}, `}
              <span>{me.userid.split('@')[0]}</span>
            </p>
          )}
          <h1>{t('home.server', { name: node.name })}</h1>
          <p className="muted">
            {node.online
              ? node.uptime > 0 && t('home.uptime', { version: node.version, time: fmt.duration(node.uptime) })
              : t('home.offline')}
          </p>
        </div>
      </header>
      <Kpis node={node} guests={guests} samples={visible ? history.samples : null} />
      <div className="row">
        <CpuByMachine guests={guests} />
        <div className="stack narrow">
          <Card title={t('home.usage')}>
            {!visible && <p className="muted">{t(node.online ? 'home.no_metrics' : 'home.offline')}</p>}
            <div className="gauges">
              {visible && (
                <>
                  <Gauge label={t('metric.cpu')} value={node.cpu} detail={t('metric.threads', { count: node.threads })} color={COLORS.cpu} />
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
      </div>
      <div className="row">
        {node.online && <TaskTerminal node={node.name} guests={guests} className="wide" />}
        {visible && (
          <ChartCard title={t('metric.network')} history={history}>
            {(samples) => (
              <Bars points={bucket(series(samples, traffic), 48)} color={COLORS.network} format={fmt.rate} label={t('metric.network')} />
            )}
          </ChartCard>
        )}
      </div>
    </>
  );
}

const KPI_ICONS = {
  cpu: 'M9 3v2M15 3v2M9 19v2M15 19v2M3 9h2M3 15h2M19 9h2M19 15h2M6 6h12v12H6zM10 10h4v4h-4z',
  memory: 'M3 8h18v8H3zM7 8v8M11 8v8M15 8v8M6 16v3M18 16v3',
  machines: 'M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01',
  network: 'M4 17 9 12l4 4 7-8M15 8h5v5',
};

function Kpi({ icon, label, value, unit, foot, chip }: { icon: keyof typeof KPI_ICONS; label: string; value: string; unit?: string; foot: string; chip?: { text: string; trend: 'up' | 'down' | 'flat' } }) {
  return (
    <div className="card kpi">
      <div>
        <p className="kpi-label">
          <span className="icon-box" aria-hidden="true">
            <svg viewBox="0 0 24 24">
              <path d={KPI_ICONS[icon]} />
            </svg>
          </span>
          {label}
        </p>
        <p className="kpi-value">
          <strong>{value}</strong>
          {unit && <span className="muted">{unit}</span>}
        </p>
      </div>
      <p className="kpi-foot">
        <span>{foot}</span>
        {chip && <span className={`chip ${chip.trend}`}>{chip.text}</span>}
      </p>
    </div>
  );
}

/** Diferença para a média do dia, com sinal escrito: a cor nunca é o único sinal. */
function trend(now: number, mean: number | null, format: (v: number) => string, margin: number) {
  if (mean == null) return undefined;
  const delta = now - mean;
  const trend = delta > margin ? 'up' : delta < -margin ? 'down' : 'flat';
  // Abaixo da margem, a diferença arredonda para zero e não ganha sinal: "−0%" não diz nada.
  const sign = { up: '+', down: '−', flat: '±' }[trend];
  return { delta, text: `${sign}${format(Math.abs(delta))}`, trend } as const;
}

function Kpis({ node, guests, samples }: { node: Node; guests: GuestRow[]; samples: Sample[] | null }) {
  const t = useT();
  const running = guests.filter((g) => g.running).length;
  const visible = node.online && node.mem_max > 0;
  const cpu = visible ? trend(node.cpu, average(samples?.map((s) => s.cpu) ?? []), fmt.percent, 0.005) : undefined;
  const mem = visible ? trend(node.mem, average(samples?.map((s) => s.mem) ?? []), fmt.bytes, node.mem_max * 0.005) : undefined;
  const traffic24 = samples?.map(traffic) ?? [];
  const lastTraffic = traffic24.findLast((v) => v != null) ?? null;
  const peak = traffic24.reduce<number | null>((max, v) => (v != null && (max == null || v > max) ? v : max), null);
  const vsDay = (text: string) => t('home.vs_day', { delta: text });
  return (
    <div className="kpis">
      {visible && (
        <>
          <Kpi
            icon="cpu"
            label={t('metric.cpu')}
            value={fmt.percent(node.cpu)}
            foot={t('metric.threads', { count: node.threads })}
            chip={cpu && { text: vsDay(cpu.text), trend: cpu.trend }}
          />
          <Kpi
            icon="memory"
            label={t('metric.memory')}
            value={fmt.bytes(node.mem)}
            foot={t('home.of_total', { total: fmt.bytes(node.mem_max) })}
            chip={mem && { text: vsDay(mem.text), trend: mem.trend }}
          />
        </>
      )}
      <Kpi
        icon="machines"
        label={t('home.machines_on')}
        value={String(running)}
        unit={`/ ${guests.length}`}
        foot={t('home.stopped', { count: guests.length - running })}
      />
      {visible && samples && (
        <Kpi icon="network" label={t('metric.network')} value={fmt.rate(lastTraffic)} foot={t('home.peak', { value: fmt.rate(peak) })} />
      )}
    </div>
  );
}

const LINE_COLORS = ['var(--accent)', 'var(--memory)', 'var(--disk)', 'var(--network)', 'var(--warn)', '#f472b6'];
/** Linhas demais viram um emaranhado; ficam as mais ativas agora. */
const MAX_LINES = 6;

function CpuByMachine({ guests }: { guests: GuestRow[] }) {
  const t = useT();
  const top = guests
    .filter((g) => g.running && !g.template)
    .sort((a, b) => b.cpu - a.cpu)
    .slice(0, MAX_LINES);
  const histories = useGuestHistories(top);
  const lines: Series[] = top.flatMap((g, i) => {
    const samples = histories?.get(guestPath(g));
    return samples ? [{ name: g.name, color: LINE_COLORS[i]!, points: series(samples, (s) => s.cpu) }] : [];
  });
  return (
    <Card title={t('home.cpu_by_machine')} className="wide" aside={<span className="muted">{t('home.last_day')}</span>}>
      {top.length === 0 ? (
        <p className="muted">{t('home.no_running')}</p>
      ) : histories == null ? (
        <Loading />
      ) : (
        <MultiLine series={lines} format={fmt.percent} label={t('home.cpu_by_machine')} limit={1} />
      )}
    </Card>
  );
}

/** Medidor em tracinhos. O número vem escrito ao lado; a cor só reforça o nível. */
export function Gauge({ label, value, detail, color }: { label: string; value: number; detail: string; color: string }) {
  const fill = value >= 0.85 ? 'var(--bad)' : value >= 0.7 ? 'var(--warn)' : color;
  return (
    <div>
      <div className="gauge-head">
        <span>{label}</span>
        <span>
          <span className="strong">{fmt.percent(value)}</span> <span className="muted">{detail}</span>
        </span>
      </div>
      <div className="ticks" aria-hidden="true">
        <div style={{ width: `${Math.min(100, value * 100)}%`, '--fill': fill } as CSSProperties} />
      </div>
    </div>
  );
}

export function Used({ label, used, total, color }: { label: string; used: number; total: number; color: string }) {
  const t = useT();
  return <Gauge label={label} value={used / total} detail={t('metric.used_of', { used: fmt.bytes(used), total: fmt.bytes(total) })} color={color} />;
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
