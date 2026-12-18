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
  const running = data.guests.filter((g) => g.running).length;
  const counts = [
    t('home.running', { count: running }),
    t('home.stopped', { count: data.guests.length - running }),
  ].join(', ');
  if (data.guests.length === 0) {
    return (
      <Card title={t('nav.machines')} className={className}>
        <p className="muted">{t('home.no_machines')}</p>
      </Card>
    );
  }
  return (
    <Card title={t('nav.machines')} className={className} aside={<span className="muted">{counts}</span>}>
      <div className="table-scroll" tabIndex={0} role="group" aria-label={t('nav.machines')}>
        <table className="machines">
          <thead>
            <tr>
              <th scope="col">{t('home.name')}</th>
              <th scope="col">{t('home.state')}</th>
              <th scope="col">{t('home.cpu_24h')}</th>
              <th scope="col" className="num">
                {t('home.cpu')}
              </th>
              <th scope="col" className="num">
                {t('metric.memory')}
              </th>
              <th scope="col" className="num">
                {t('metric.disk')}
              </th>
              {data.external && <th scope="col">{t('home.access')}</th>}
            </tr>
          </thead>
          <tbody>
            {data.guests.map((g) => (
              <Row key={guestPath(g)} guest={g} external={data.external} />
            ))}
          </tbody>
        </table>
      </div>
    </Card>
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
      </td>
      <td>
        <Badge on={g.running}>{t(g.running ? 'guest.running' : 'guest.stopped')}</Badge>
      </td>
      <td>{samples && <Spark points={series(samples, (s) => s.cpu)} color={COLORS.cpu} />}</td>
      <td className="num">{fmt.percent(g.running ? g.cpu : null)}</td>
      <td className="num">{fmt.bytes(g.running ? g.mem : null)}</td>
      <td className="num">{fmt.percent(disk)}</td>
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
