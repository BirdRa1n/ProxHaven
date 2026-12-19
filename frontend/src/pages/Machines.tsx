import { useState } from 'react';
import { Link } from 'react-router';
import { guestPath } from '../api/client';
import { useGuestHistory } from '../api/history';
import { useOverview } from '../api/live';
import type { External, GuestRow, Overview } from '../api/types';
import { series } from '../charts/points';
import { Spark } from '../charts/Spark';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { Badge, Card, Loading } from '../ui';
import { COLORS } from '../ui/colors';
import { kindLabel } from './guestKind';

/** Acima disto, a tabela mostra só a quantidade; a lista fica na tela da máquina. */
const MAX_PORTS = 3;

export function Machines() {
  const t = useT();
  const { data } = useOverview();
  return (
    <>
      <h1>{t('nav.machines')}</h1>
      {data ? <MachinesCard data={data} /> : <Loading />}
    </>
  );
}

export function MachinesCard({ data, className }: { data: Overview; className?: string }) {
  const t = useT();
  const [sort, setSort] = useState<Sort | null>(null);
  const running = data.guests.filter((g) => g.running).length;
  const counts = [
    t('home.running', { count: running }),
    t('home.stopped', { count: data.guests.length - running }),
  ].join(', ');
  if (data.guests.length === 0) {
    return (
      <Card title={t('nav.machines')} icon="machines" className={className}>
        <p className="muted">{t('home.no_machines')}</p>
      </Card>
    );
  }
  return (
    <Card title={t('nav.machines')} icon="machines" className={className} aside={<span className="muted">{counts}</span>}>
      <div className="table-scroll" tabIndex={0} role="group" aria-label={t('nav.machines')}>
        <table className="machines">
          <thead>
            <tr>
              <Sortable column="name" sort={sort} onSort={setSort} label={t('home.name')} />
              <Sortable column="state" sort={sort} onSort={setSort} label={t('home.state')} />
              <th scope="col">{t('home.cpu_24h')}</th>
              <Sortable column="cpu" sort={sort} onSort={setSort} label={t('home.cpu')} />
              <Sortable column="mem" sort={sort} onSort={setSort} label={t('metric.memory')} />
              <Sortable column="disk" sort={sort} onSort={setSort} label={t('metric.disk')} />
              {data.external && <th scope="col">{t('home.access')}</th>}
            </tr>
          </thead>
          <tbody>
            {sorted(data.guests, sort).map((g) => (
              <Row key={guestPath(g)} guest={g} external={data.external} />
            ))}
          </tbody>
        </table>
      </div>
    </Card>
  );
}

type Column = 'name' | 'state' | 'cpu' | 'mem' | 'disk';
interface Sort {
  column: Column;
  ascending: boolean;
}

const diskShare = (g: GuestRow) => (g.disk == null || g.disk_max === 0 ? -1 : g.disk / g.disk_max);

/** Desligada conta como abaixo de zero, para ir ao fim na ordem decrescente. */
const VALUES: Record<Exclude<Column, 'name'>, (g: GuestRow) => number> = {
  state: (g) => (g.running ? 0 : 1),
  cpu: (g) => (g.running ? g.cpu : -1),
  mem: (g) => (g.running ? g.mem : -1),
  disk: diskShare,
};

/** Sem ordem escolhida, fica a do Proxmox. */
function sorted(guests: GuestRow[], sort: Sort | null) {
  if (!sort) return guests;
  const { column, ascending } = sort;
  const compare = (a: GuestRow, b: GuestRow) =>
    column === 'name' ? a.name.localeCompare(b.name) : VALUES[column](a) - VALUES[column](b);
  return [...guests].sort((a, b) => (ascending ? compare(a, b) : compare(b, a)));
}

function Sortable({ column, sort, onSort, label }: { column: Column; sort: Sort | null; onSort: (sort: Sort) => void; label: string }) {
  const current = sort?.column === column ? sort : null;
  // Números começam do maior, que é o que se procura numa tabela de consumo.
  const first = column === 'name' || column === 'state';
  const numeric = !first;
  return (
    <th scope="col" className={numeric ? 'num' : undefined} aria-sort={current ? (current.ascending ? 'ascending' : 'descending') : undefined}>
      <button type="button" className="sort" onClick={() => onSort({ column, ascending: current ? !current.ascending : first })}>
        {label}
        <svg viewBox="0 0 12 12" aria-hidden="true">
          <path d={current ? (current.ascending ? 'M3 7.5 6 4.5l3 3' : 'M3 4.5 6 7.5l3-3') : 'M3 4.5 6 2l3 2.5M3 7.5 6 10l3-2.5'} />
        </svg>
      </button>
    </th>
  );
}

/** Três barrinhas que acendem com o uso. Enfeite: o número vem logo ao lado. */
function Level({ value }: { value: number | null }) {
  if (value == null) return null;
  const color = value >= 0.85 ? 'var(--bad)' : value >= 0.7 ? 'var(--warn)' : 'var(--accent)';
  const lit = 1 + Number(value >= 0.4) + Number(value >= 0.7);
  return (
    <svg className="level" viewBox="0 0 12 12" aria-hidden="true">
      {[0, 1, 2].map((i) => (
        <rect key={i} x={i * 4.5} y={8 - i * 3} width={3} height={4 + i * 3} rx={0.6} fill={i < lit ? color : 'var(--tick)'} />
      ))}
    </svg>
  );
}

function Row({ guest: g, external }: { guest: GuestRow; external: External | null }) {
  const t = useT();
  const { samples } = useGuestHistory(g.node, g.kind, g.vmid);
  const disk = g.disk == null || g.disk_max === 0 ? null : g.disk / g.disk_max;
  return (
    <tr>
      <td>
        <Link to={`/machines/${guestPath(g)}`}>{g.name}</Link>
        <span className="sub">{`${kindLabel(g.kind)} ${g.vmid}`}</span>
      </td>
      <td>
        <Badge on={g.running}>{t(g.running ? 'guest.running' : 'guest.stopped')}</Badge>
      </td>
      <td>{samples && <Spark points={series(samples, (s) => s.cpu)} color={COLORS.cpu} />}</td>
      <td className="num">
        <Level value={g.running ? g.cpu : null} />
        {fmt.percent(g.running ? g.cpu : null)}
      </td>
      <td className="num">{fmt.bytes(g.running ? g.mem : null)}</td>
      <td className="num">
        <Level value={disk} />
        {fmt.percent(disk)}
      </td>
      {external && (
        <td>
          <Access external={external} vmid={g.vmid} />
        </td>
      )}
    </tr>
  );
}

function Access({ external, vmid }: { external: External; vmid: number }) {
  const t = useT();
  const routes = external.routes.filter((r) => r.vmid === vmid).length;
  const ports = openPorts(external, vmid);
  if (routes === 0 && ports.length === 0) return <span className="muted">{t('access.lan')}</span>;
  return (
    <>
      {routes > 0 && <div>{t('access.routes', { count: routes })}</div>}
      {ports.length > 0 && (
        <div>
          {ports.length > MAX_PORTS
            ? t('access.port_count', { count: ports.length })
            : t('access.ports', { count: ports.length, ports: fmt.list(ports) })}
        </div>
      )}
    </>
  );
}

export function openPorts(external: External, vmid: number): string[] {
  const ports = external.rules.filter((r) => r.enabled && r.vmid === vmid).map((r) => r.port);
  return [...new Set(ports)].sort((a, b) => a - b).map(String);
}
