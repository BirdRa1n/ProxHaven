import { type CSSProperties, useState } from 'react';
import { Link } from 'react-router';
import { guestPath, type Range } from '../api/client';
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
import { Card, Icon, type IconName, Loading, Segmented } from '../ui';
import { COLORS } from '../ui/colors';
import { alertKey, useAlertText } from './alerts';
import { MachinesCard } from './Machines';
import { TaskTerminal } from './Tasks';
import { UpdateOffer } from './Updates';

export function Home() {
  const { data } = useOverview();
  if (!data) return <Loading />;
  const several = data.nodes.length > 1;
  return (
    <>
      <Greeting data={data} />
      {data.nodes.map((node, i) => (
        <NodeSection key={node.name} node={node} data={data} alerts={i === 0 ? data.alerts : null} titled={several} />
      ))}
      <MachinesCard data={data} />
      {data.external && <ExternalCard external={data.external} />}
    </>
  );
}

/** Saudação pela hora local de quem usa o painel. */
function greeting(hour: number) {
  return hour < 5 ? 'evening' : hour < 12 ? 'morning' : hour < 18 ? 'afternoon' : 'evening';
}

function Greeting({ data }: { data: Overview }) {
  const t = useT();
  const { me } = useSession();
  const node = data.nodes.length === 1 ? data.nodes[0]! : null;
  const summary = node
    ? node.online
      ? t('home.summary', { name: node.name, time: fmt.duration(node.uptime), version: node.version })
      : t('home.summary_offline', { name: node.name })
    : t('home.summary_many', { count: data.nodes.length, online: data.nodes.filter((n) => n.online).length });
  return (
    <header className="page-head">
      <div>
        <h1>
          {`${t(`home.greeting.${greeting(new Date().getHours())}`)}, `}
          <span className="accent">{me.userid.split('@')[0]}</span>
        </h1>
        <p className="muted">{summary}</p>
      </div>
      <div className="actions">
        <UpdateOffer />
        {data.alerts.length > 0 && (
          <a className="button primary" href="#alerts">
            <Icon name="warning" />
            {t('home.view_alerts')}
            <span className="pill">{data.alerts.length}</span>
          </a>
        )}
        <Link className="button" to="/machines">
          <Icon name="machines" />
          {t('home.all_machines')}
        </Link>
      </div>
    </header>
  );
}

const average = (values: (number | null)[]) => {
  const known = values.filter((v): v is number => v != null);
  return known.length ? known.reduce((a, b) => a + b, 0) / known.length : null;
};

function NodeSection({ node, data, alerts, titled }: { node: Node; data: Overview; alerts: Alert[] | null; titled: boolean }) {
  const t = useT();
  const visible = node.online && node.mem_max > 0;
  const history = useNodeHistory(visible ? node.name : null);
  const storages = data.storages.filter((s) => s.node === node.name && s.active && s.total > 0);
  const guests = data.guests.filter((g) => g.node === node.name);
  return (
    <>
      {titled && (
        <h2 className="section-title">
          <span className={`dot ${node.online ? 'on' : ''}`} aria-hidden="true" />
          {t('home.server', { name: node.name })}
          <span className="muted">
            {node.online ? node.uptime > 0 && t('home.uptime', { version: node.version, time: fmt.duration(node.uptime) }) : t('home.offline')}
          </span>
        </h2>
      )}
      <Kpis node={node} guests={guests} samples={visible ? history.samples : null} />
      <div className="row">
        <CpuByMachine guests={guests} />
        <Card title={t('home.usage')} icon="bars" className="narrow usage">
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
          {alerts && <Attention alerts={alerts} />}
        </Card>
      </div>
      <div className="row">
        {node.online && <TaskTerminal node={node.name} guests={guests} className="wide" />}
        {visible && (
          <ChartCard title={t('metric.network')} icon="traffic" history={history}>
            {(samples) => (
              <Bars points={bucket(series(samples, traffic), 48)} color={COLORS.network} format={fmt.rate} label={t('metric.network')} />
            )}
          </ChartCard>
        )}
      </div>
    </>
  );
}

function Kpi({ icon, label, value, unit, foot, chip }: { icon: IconName; label: string; value: string; unit?: string; foot: string; chip?: { text: string; trend: 'up' | 'down' | 'flat' } }) {
  return (
    <div className="card kpi">
      <div>
        <p className="kpi-label">
          <span className="icon-box" aria-hidden="true">
            <Icon name={icon} />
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
        <Kpi icon="traffic" label={t('metric.network')} value={fmt.rate(lastTraffic)} foot={t('home.peak', { value: fmt.rate(peak) })} />
      )}
    </div>
  );
}

const LINE_COLORS = ['var(--accent)', 'var(--memory)', 'var(--disk)', 'var(--network)', 'var(--warn)', 'var(--extra)'];
/** Linhas demais viram um emaranhado; ficam as mais ativas agora. */
const MAX_LINES = 6;
const RANGES: Range[] = ['day', 'week', 'month'];

function CpuByMachine({ guests }: { guests: GuestRow[] }) {
  const t = useT();
  const [range, setRange] = useState<Range>('day');
  const [style, setStyle] = useState<'lines' | 'areas'>('lines');
  const top = guests
    .filter((g) => g.running && !g.template)
    .sort((a, b) => b.cpu - a.cpu)
    .slice(0, MAX_LINES);
  const histories = useGuestHistories(top, range);
  const lines: Series[] = top.flatMap((g, i) => {
    const samples = histories?.get(guestPath(g));
    return samples ? [{ name: g.name, color: LINE_COLORS[i]!, points: series(samples, (s) => s.cpu) }] : [];
  });
  const long = range !== 'day';
  const tools = (
    <div className="card-tools">
      <Segmented label={t('home.period')} value={range} onChange={setRange} options={RANGES.map((r) => ({ value: r, label: t(`home.range.${r}`) }))} />
      <Segmented
        label={t('home.chart_style')}
        value={style}
        onChange={setStyle}
        options={[
          { value: 'lines', label: t('home.lines'), icon: 'lines' },
          { value: 'areas', label: t('home.areas'), icon: 'areas' },
        ]}
      />
    </div>
  );
  return (
    <Card title={t('home.cpu_by_machine')} icon="clock" className="wide" aside={tools}>
      {top.length === 0 ? (
        <p className="muted">{t('home.no_running')}</p>
      ) : histories == null ? (
        <Loading />
      ) : (
        <MultiLine
          series={lines}
          format={fmt.percent}
          label={`${t('home.cpu_by_machine')}, ${t(`home.last.${range}`)}`}
          limit={1}
          height={260}
          area={style === 'areas'}
          since={range === 'day' ? undefined : t(`chart.ago_${range}`)}
          empty={range === 'day' ? undefined : t(`chart.empty_${range}`)}
          timeFormat={long ? fmt.moment : fmt.time}
        />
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

/** Pontos de atenção, no fim do uso do servidor. Cada um leva à tela que resolve. */
function Attention({ alerts }: { alerts: Alert[] }) {
  const t = useT();
  const text = useAlertText();
  return (
    <section className={`attention ${alerts.length ? '' : 'calm'}`} id="alerts" aria-label={t('home.alerts')} tabIndex={-1}>
      <h3>
        <Icon name={alerts.length ? 'warning' : 'check'} />
        {alerts.length ? t('home.attention', { count: alerts.length }) : t('home.alerts')}
      </h3>
      {alerts.length === 0 ? (
        <p className="muted">{t('home.no_alerts')}</p>
      ) : (
        <ul>
          {alerts.map((a) => {
            const { title, hint, to } = text(a);
            return (
              <li key={alertKey(a)}>
                <span className="mark" aria-hidden="true" />
                <div>
                  {to ? <Link to={to}>{title}</Link> : <span>{title}</span>}
                  {hint && <div className="muted">{hint}</div>}
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </section>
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
  const entries = [
    ...(external.routes.length > 0 ? [{ name: 'Cloudflare', icon: 'globe' as const, text: t('access.routes', { count: external.routes.length }) }] : []),
    ...[...servers].map(([name, ports]) => ({
      name,
      icon: 'server' as const,
      text:
        ports.size > 0
          ? t('access.ports', { count: ports.size, ports: fmt.list([...ports].sort((a, b) => a - b).map(String)) })
          : t('access.no_ports'),
    })),
  ];
  return (
    <Card title={t('home.external')} icon="globe">
      {entries.length === 0 ? (
        <p className="muted">{t('access.no_ports')}</p>
      ) : (
        <ul className="access-list">
          {entries.map((e) => (
            <li key={e.name}>
              <span className="icon-box" aria-hidden="true">
                <Icon name={e.icon} />
              </span>
              <div>
                <div className="strong">{e.name}</div>
                <div className="muted">{e.text}</div>
              </div>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
