import { useEffect, useState } from 'react';
import { Link, useParams } from 'react-router';
import { ApiError, api, guestPath } from '../api/client';
import { useGuestHistory } from '../api/history';
import { useOverview } from '../api/live';
import { useSession } from '../api/session';
import type { External, Guest as GuestData, GuestKind, GuestPage, GuestRef } from '../api/types';
import { Area } from '../charts/Area';
import { Bars } from '../charts/Bars';
import { ChartCard } from '../charts/ChartCard';
import { Line } from '../charts/Line';
import { bucket, series, traffic } from '../charts/points';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { Badge, Card, Loading, Meter, Problem, Ring } from '../ui';
import { COLORS } from '../ui/colors';
import { isGuestKind } from './guestKind';
import { openPorts } from './Machines';
import { PowerButtons, PowerStatus, usePower } from './Power';
import { GuestTabs } from './GuestTabs';
import { GuestNetwork } from './network/GuestNetwork';
import { Removed } from './Removed';
import { UsageCards } from './Usage';
import { webAddress } from './webAddress';

export function Guest() {
  const { node = '', kind = '', vmid = '' } = useParams();
  if (!isGuestKind(kind) || !/^\d+$/.test(vmid)) return <Removed />;
  // A chave recomeça a tela do zero ao trocar de máquina.
  return <GuestView key={`${node}/${kind}/${vmid}`} node={node} kind={kind} vmid={Number(vmid)} />;
}

function usePage(node: string, kind: GuestKind, vmid: number, running: boolean | undefined) {
  const [page, setPage] = useState<GuestPage | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [attempt, setAttempt] = useState(0);
  // Relê ao ligar ou desligar: o endereço e as ações mudam.
  useEffect(() => {
    let current = true;
    api.guest({ node, kind, vmid }, { background: true }).then(
      (loaded) => {
        if (!current) return;
        setPage(loaded);
        setError(null);
      },
      (problem: unknown) => current && setError(problem),
    );
    return () => {
      current = false;
    };
  }, [node, kind, vmid, running, attempt]);
  return { page, error, retry: () => setAttempt((n) => n + 1) };
}

function GuestView({ node, kind, vmid }: GuestRef) {
  const t = useT();
  const { data } = useOverview();
  const { me } = useSession();
  const live = data?.guests.find((g) => g.node === node && g.kind === kind && g.vmid === vmid);
  const { page, error, retry } = usePage(node, kind, vmid, live?.running);
  const history = useGuestHistory(node, kind, vmid);
  const power = usePower({ node, kind, vmid });

  if (error instanceof ApiError && error.code === 'guest.not_found') return <Removed />;
  if (!page) return error ? <Problem error={error} onRetry={retry} /> : <Loading />;
  if (data && !live) return <Removed />;

  const guest: GuestData = live ?? page.guest;
  return (
    <>
      <header className="page-head">
        <div>
          <div className="title-line">
            <h1>{guest.name}</h1>
            <Badge on={guest.running}>
              {guest.running ? t('guest.up_for', { time: fmt.duration(guest.uptime) }) : t('guest.stopped')}
            </Badge>
          </div>
          <p className="muted">{t(`guest.${kind}`, { vmid, node })}</p>
        </div>
        {page.can.power && !guest.template && <PowerButtons power={power} name={guest.name} running={guest.running} />}
        {page.can.console && guest.running && (
          <Link className="button primary" to={`/machines/${guestPath(guest)}/console`}>
            {t('action.console')}
          </Link>
        )}
      </header>
      <PowerStatus state={power.state} />
      <GuestTabs guest={guest} />
      <div className="row">
        <AddressCard guest={guest} ip={live?.ip ?? page.detail.ip} page={page} external={data?.external ?? null} />
        <div className="stack wide">
          <ConfigCard guest={guest} page={page} />
          <ResourcesCard guest={guest} />
        </div>
      </div>
      {me.capabilities.admin && !guest.template && <GuestNetwork guest={guest} ip={live?.ip ?? page.detail.ip} />}
      <div className="row">
        <ChartCard title={t('metric.cpu')} icon="cpu" history={history}>
          {(samples) => (
            <Area points={series(samples, (s) => s.cpu)} color={COLORS.cpu} format={fmt.percent} label={t('metric.cpu')} />
          )}
        </ChartCard>
        <ChartCard title={t('metric.memory')} icon="memory" history={history}>
          {(samples) => (
            <Line points={series(samples, (s) => s.mem)} color={COLORS.memory} format={fmt.bytes} label={t('metric.memory')} />
          )}
        </ChartCard>
      </div>
      {me.capabilities.admin && kind === 'lxc' && guest.running && <UsageCards place={vmid} />}
      <div className="row">
        <StoragesCard page={page} node={node} />
        <ChartCard title={t('metric.network')} icon="traffic" history={history}>
          {(samples) => (
            <Bars points={bucket(series(samples, traffic), 48)} color={COLORS.network} format={fmt.rate} label={t('metric.network')} />
          )}
        </ChartCard>
      </div>
    </>
  );
}

function AddressCard({ guest, ip: known, page, external }: { guest: GuestData; ip: string | null; page: GuestPage; external: External | null }) {
  const t = useT();
  const ip = guest.running ? known : null;
  const hint = ip ? 'guest.local_address' : guest.running ? 'guest.ip_unknown' : 'guest.ip_stopped';
  return (
    <Card title={t('guest.address')} icon="network" className="narrow">
      <p className="big">{ip ?? t('guest.no_ip')}</p>
      <p className="muted">{t(hint)}</p>
      <dl className="list divided fact">
        {external && (
          <div>
            <dt>{t('guest.exposure')}</dt>
            <Exposure external={external} vmid={guest.vmid} />
          </div>
        )}
        <div>
          <dt>{t('guest.onboot')}</dt>
          <dd>{t(page.detail.onboot ? 'app.yes' : 'app.no')}</dd>
        </div>
      </dl>
    </Card>
  );
}

function Exposure({ external, vmid }: { external: External; vmid: number }) {
  const t = useT();
  const routes = external.routes.filter((r) => r.vmid === vmid);
  const ports = openPorts(external, vmid);
  if (routes.length === 0 && ports.length === 0) return <dd>{t('access.lan')}</dd>;
  return (
    <>
      {routes.map((r) => (
        <dd key={`${r.tunnel} ${r.url}`}>
          {webAddress(r.url) ? (
            <a href={webAddress(r.url)} target="_blank" rel="noreferrer">
              {r.url}
            </a>
          ) : (
            r.url
          )}
        </dd>
      ))}
      {ports.length > 0 && <dd>{t('access.ports', { count: ports.length, ports: fmt.list(ports) })}</dd>}
    </>
  );
}

function ConfigCard({ guest, page }: { guest: GuestData; page: GuestPage }) {
  const t = useT();
  const facts: [string, string][] = [
    ['metric.cpu', t('metric.cores', { count: guest.cores })],
    ['metric.memory', fmt.bytes(guest.mem_max)],
    ['metric.disk', fmt.bytes(guest.disk_max || null)],
    ['guest.storage', page.detail.storage ?? t('app.unknown')],
    ['guest.os', page.detail.os || t('app.unknown')],
  ];
  return (
    <Card title={t('guest.config')} icon="cpu">
      <dl className="facts">
        {facts.map(([key, value]) => (
          <div key={key}>
            <dt>{t(key)}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </Card>
  );
}

function ResourcesCard({ guest: g }: { guest: GuestData }) {
  const t = useT();
  const ring = (label: string, color: string, value: number | null, hint: string) => (
    <Ring label={label} color={color} value={value} text={fmt.percent(value)} hint={g.running ? hint : t('guest.stopped')} />
  );
  const of = (used: number, total: number) => t('metric.used_of', { used: fmt.bytes(used), total: fmt.bytes(total) });
  const part = (used: number | null, total: number) => (g.running && used != null && total > 0 ? used / total : null);
  return (
    <Card title={t('home.resources')} icon="bars">
      <div className="rings">
        {ring(t('metric.cpu'), COLORS.cpu, g.running ? g.cpu : null, t('metric.cores', { count: g.cores }))}
        {ring(t('metric.memory'), COLORS.memory, part(g.mem, g.mem_max), of(g.mem, g.mem_max))}
        {ring(t('metric.disk'), COLORS.disk, part(g.disk, g.disk_max), g.disk == null ? t('guest.disk_unknown') : of(g.disk, g.disk_max))}
      </div>
    </Card>
  );
}

function StoragesCard({ page, node }: { page: GuestPage; node: string }) {
  const t = useT();
  const storages = page.storages.filter((s) => s.node === node && s.active && s.total > 0);
  return (
    <Card title={t('guest.storages')} icon="server" aside={<span className="muted">{t('guest.storages_hint')}</span>}>
      <ul className="list">
        {storages.map((s) => {
          const own = s.name === page.detail.storage;
          return (
            <li key={s.name}>
              <div className="card-head storage-head">
                <span className={own ? 'strong' : 'muted'}>
                  {s.name}
                  {own && <span className="sr-only">{` (${t('guest.this_storage')})`}</span>}
                </span>
                <span className="muted">{t('metric.used_of', { used: fmt.bytes(s.used), total: fmt.bytes(s.total) })}</span>
              </div>
              <Meter value={s.used / s.total} color={own ? COLORS.disk : 'var(--idle)'} />
            </li>
          );
        })}
      </ul>
    </Card>
  );
}
