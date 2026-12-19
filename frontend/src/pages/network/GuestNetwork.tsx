import { useState } from 'react';
import { Link } from 'react-router';
import { useNetwork } from '../../api/network';
import type { GuestTask, TaskView } from '../../api/network-types';
import type { Guest } from '../../api/types';
import { useT } from '../../i18n';
import { Button, Card, Loading, Problem } from '../../ui';
import { ForwardList } from './ForwardList';
import type { LoadedNetwork } from './NetworkArea';
import { ConfirmOp, TaskProgress } from './parts';
import { PortForm } from './PortForm';
import { RouteList } from './RouteList';
import { TunnelStatus } from './Tunnel';

/** Portas, túneis e endereços de uma máquina, para administradores. */
export function GuestNetwork({ guest, ip }: { guest: Guest; ip: string | null }) {
  const t = useT();
  const net = useNetwork();
  const { view, error } = net;
  return (
    <Card title={t('nav.network')} icon="network">
      {!view && (error ? <Problem error={error} onRetry={() => void net.reload()} /> : <Loading />)}
      {view && <Content net={{ ...net, view }} guest={guest} ip={ip} />}
    </Card>
  );
}

type Removal = 'wireguard' | 'cloudflared';

function Content({ net, guest, ip }: { net: LoadedNetwork; guest: Guest; ip: string | null }) {
  const t = useT();
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<Removal | null>(null);
  const [task, setTask] = useState<TaskView | null>(null);
  const { vmid, name } = guest;
  const { view } = net;
  const forwards = view.forwards.filter((f) => (f.target.kind === 'guest' ? f.target.vmid === vmid : f.target.ip === ip));
  const tunnels = view.tunnels.filter((x) => x.place.kind === 'guest' && x.place.vmid === vmid);
  const members = view.vps.flatMap((vps) =>
    vps.peers.filter((p) => p.role.kind === 'guest' && p.role.vmid === vmid).map((peer) => ({ vps, peer })),
  );
  const canRun = view.editable && guest.kind === 'lxc' && guest.running;
  const removal: Record<Removal, GuestTask> = { wireguard: { task: 'remove_wireguard' }, cloudflared: { task: 'remove_cloudflared' } };
  return (
    <div className="list divided">
      {!view.editable && view.takeover.stage.stage !== 'not_needed' && (
        <p>
          <Link to="/network/takeover">{t('net.read_only_link')}</Link>
        </p>
      )}
      <section>
        <h3>{t('net.ports')}</h3>
        <ForwardList net={net} forwards={forwards} showVps />
        {view.editable && view.vps.length > 0 && (
          <div className="actions after">
            <Button onClick={() => setAdding(true)}>{t('net.port.add')}</Button>
          </div>
        )}
      </section>
      <section>
        <h3>{t('net.cloudflare')}</h3>
        {tunnels.length === 0 && <p className="muted">{t('net.own.no_cloudflare')}</p>}
        {tunnels.map((tunnel) => (
          <div key={tunnel.tunnel} className="stack">
            <div className="title-line">
              <span>{tunnel.name}</span>
              <TunnelStatus state={tunnel.state} />
            </div>
            <RouteList net={net} tunnel={tunnel} />
          </div>
        ))}
        {canRun && tunnels.length > 0 && (
          <div className="actions after">
            <Button onClick={() => setRemoving('cloudflared')}>{t('net.own.remove_cloudflared')}</Button>
          </div>
        )}
      </section>
      <section>
        <h3>{t('net.own.wireguard')}</h3>
        {members.length === 0 && <p className="muted">{t('net.own.no_tunnel')}</p>}
        <ul className="list">
          {members.map(({ vps, peer }) => (
            <li key={peer.key}>
              <Link to={`/network/vps/${vps.id}`}>{t('net.own.member', { vps: vps.name, address: peer.address })}</Link>
            </li>
          ))}
        </ul>
        {canRun && members.length > 0 && (
          <div className="actions after">
            <Button onClick={() => setRemoving('wireguard')}>{t('net.own.remove_wireguard')}</Button>
          </div>
        )}
      </section>
      {task && <TaskProgress key={task.id} net={net} start={task} name={name} removing />}
      {adding && <PortForm net={net} vmid={vmid} onClose={() => setAdding(false)} />}
      {removing && (
        <ConfirmOp
          net={net}
          op={{ op: 'run_guest_task', vmid, task: removal[removing] }}
          title={t(`net.own.remove_${removing}_title`, { name })}
          text={t(`net.own.remove_${removing}_text`)}
          action={t('app.remove')}
          danger
          onClose={() => setRemoving(null)}
          onDone={(reply) => reply.reply === 'task' && setTask(reply.task)}
        />
      )}
    </div>
  );
}
