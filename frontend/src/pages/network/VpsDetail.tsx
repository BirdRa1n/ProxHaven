import { useRef, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { serverNow } from '../../api/client';
import type { PeerView, TaskView, VpsView } from '../../api/network-types';
import { useT } from '../../i18n';
import { fmt } from '../../i18n/format';
import { Button, Card, Dialog, Field, Status } from '../../ui';
import { type LoadedNetwork, useLoadedNetwork } from './NetworkArea';
import { ConfirmOp, FormDialog, GuestField, OpButton, TaskProgress, TextField, useNames } from './parts';
import { VPS_TONES } from './Vps';

/** O WireGuard renova o contato a cada 2 minutos; depois de 3, o participante está fora. */
const CONTACT_SECONDS = 180;
const IDENTITY_COMMAND = 'ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub';

export function VpsDetail() {
  const t = useT();
  const net = useLoadedNetwork();
  const { id } = useParams();
  const vps = net.view.vps.find((v) => String(v.id) === id);
  if (!vps) {
    return (
      <>
        <h1>{t('net.server.missing')}</h1>
        <Link to="/network/vps">{t('net.server.back')}</Link>
      </>
    );
  }
  return <Detail key={vps.id} net={net} vps={vps} />;
}

function Detail({ net, vps }: { net: LoadedNetwork; vps: VpsView }) {
  const t = useT();
  const navigate = useNavigate();
  const names = useNames(net.view);
  const [asking, setAsking] = useState<'remove' | 'rotate' | null>(null);
  const close = () => setAsking(null);
  const affected = net.view.forwards.filter((f) => f.vps === vps.id && f.enabled);
  const { editable } = net.view;
  const hasWireguard = vps.state === 'ready' || vps.state === 'not_connected';
  return (
    <>
      <header className="page-head">
        <div>
          <div className="title-line">
            <h1>{vps.name}</h1>
            <Status tone={VPS_TONES[vps.state]}>{t(`net.server.state.${vps.state}`)}</Status>
          </div>
          <p className="muted">{vps.checked_at != null && t('net.server.checked', { time: fmt.time(vps.checked_at * 1000) })}</p>
        </div>
        {editable && vps.state === 'ready' && <Button onClick={() => setAsking('rotate')}>{t('net.server.rotate')}</Button>}
        {editable && (
          <Button variant="danger" onClick={() => setAsking('remove')}>
            {t('net.server.remove')}
          </Button>
        )}
      </header>
      <div className="row">
        <Connection net={net} vps={vps} />
        {(hasWireguard || vps.peers.length > 0) && <Peers net={net} vps={vps} canAdd={editable && hasWireguard} />}
      </div>
      {asking === 'rotate' && (
        <ConfirmOp
          net={net}
          op={{ op: 'rotate_keys', id: vps.id }}
          title={t('net.server.rotate_title', { name: vps.name })}
          text={t('net.server.rotate_text')}
          action={t('net.server.rotate')}
          onClose={close}
        />
      )}
      {asking === 'remove' && (
        <ConfirmOp
          net={net}
          op={{ op: 'remove_vps', id: vps.id, forwards: affected.map((f) => f.id) }}
          title={t('net.server.remove_title', { name: vps.name })}
          text={t('net.server.remove_text')}
          action={t('net.server.remove')}
          danger
          onClose={close}
          onDone={() => void navigate('/network/vps')}
        >
          {affected.length > 0 && (
            <div className="notice warn">
              <p>{t('net.server.remove_ports', { count: affected.length })}</p>
              <ul>
                {affected.map((f) => (
                  <li key={f.id}>
                    {t('net.port.short', { port: f.port, protocol: t(`protocol.${f.protocol}`), target: names.target(f.target) })}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </ConfirmOp>
      )}
    </>
  );
}

function Connection({ net, vps }: { net: LoadedNetwork; vps: VpsView }) {
  const t = useT();
  const { id, state, seen_host_key: seen } = vps;
  const [accepting, setAccepting] = useState<string | null>(null);
  const help = state === 'untrusted' && !seen ? 'untrusted_unseen' : state;
  const facts: [string, string | null][] = [
    ['net.server.ssh', `${vps.user}@${vps.host}:${vps.port}`],
    ['net.server.public_address', vps.address],
    ['net.server.gateway', vps.gateway],
    ['net.server.interface', vps.public],
  ];
  return (
    <Card title={t('net.server.connection')} className="narrow">
      <div className="stack">
        <p>{t(`net.server.help.${help}`, { port: vps.port, user: vps.user })}</p>
        {(state === 'untrusted' || state === 'host_key_changed') && seen && <code className="code">{IDENTITY_COMMAND}</code>}
        {(state === 'untrusted' || state === 'host_key_changed') && seen && (
          <div>
            <div className="muted">{t('net.server.identity')}</div>
            <code className="code">{seen}</code>
          </div>
        )}
        {net.view.editable && (
          <div className="actions">
            {state === 'untrusted' && seen && (
              <OpButton net={net} op={{ op: 'trust_host_key', id, key: seen }} primary>
                {t('net.server.trust')}
              </OpButton>
            )}
            {state === 'host_key_changed' && seen && (
              <Button variant="danger" onClick={() => setAccepting(seen)}>
                {t('net.server.accept')}
              </Button>
            )}
            {state === 'no_wireguard' && (
              <OpButton net={net} op={{ op: 'install_wireguard', id }} primary>
                {t('net.server.install')}
              </OpButton>
            )}
            {state === 'not_connected' && (
              <OpButton net={net} op={{ op: 'connect_host', id }} primary>
                {t('net.server.connect')}
              </OpButton>
            )}
            {!(state === 'untrusted' && seen) && (
              <OpButton net={net} op={{ op: 'detect_vps', id }}>
                {t(state === 'ready' || state === 'no_wireguard' || state === 'not_connected' ? 'net.server.detect' : 'app.retry')}
              </OpButton>
            )}
          </div>
        )}
        <dl className="facts">
          {facts.map(
            ([label, value]) =>
              value && (
                <div key={label}>
                  <dt>{t(label)}</dt>
                  <dd>{value}</dd>
                </div>
              ),
          )}
        </dl>
      </div>
      {accepting && (
        <ConfirmOp
          net={net}
          op={{ op: 'trust_host_key', id, key: accepting }}
          title={t('net.server.accept_title', { name: vps.name })}
          text={t('net.server.accept_text')}
          action={t('net.server.accept')}
          danger
          onClose={() => setAccepting(null)}
        >
          <code className="code">{accepting}</code>
        </ConfirmOp>
      )}
    </Card>
  );
}

function Peers({ net, vps, canAdd }: { net: LoadedNetwork; vps: VpsView; canAdd: boolean }) {
  const t = useT();
  const names = useNames(net.view);
  const [adding, setAdding] = useState<'device' | 'guest' | null>(null);
  const [removing, setRemoving] = useState<PeerView | null>(null);
  const [name, setName] = useState('');
  const [machine, setMachine] = useState('');
  // Fica só nesta tela: ao sair dela, a chave do aparelho some.
  const [config, setConfig] = useState<{ name: string; text: string } | null>(null);
  const [task, setTask] = useState<TaskView | null>(null);
  const nameOf = (p: PeerView) =>
    p.role.kind === 'guest' ? names.guest(p.role.vmid) : p.role.kind === 'host' ? t('net.peer.host') : (p.name ?? t(`net.peer.${p.role.kind}`));
  return (
    <Card title={t('net.peer.title')} className="wide">
      {vps.peers.length === 0 && <p className="muted">{t('net.peer.none')}</p>}
      <ul className="list divided">
        {vps.peers.map((p) => (
          <li key={p.key} className="entry">
            <div>
              <div className="title-line">
                <span className="strong">{nameOf(p)}</span>
                <Contact seen={p.last_seen} silent={vps.state !== 'ready' && vps.state !== 'not_connected'} />
              </div>
              <div className="muted">
                {p.address}
                {p.last_seen != null && `. ${t('net.peer.traffic', { rx: fmt.bytes(p.rx), tx: fmt.bytes(p.tx) })}`}
              </div>
            </div>
            {net.view.editable && p.role.kind !== 'host' && (
              <Button aria-label={t('net.peer.remove_named', { name: nameOf(p) })} onClick={() => setRemoving(p)}>
                {t('app.remove')}
              </Button>
            )}
          </li>
        ))}
      </ul>
      {canAdd && (
        <div className="actions">
          <Button onClick={() => setAdding('guest')}>{t('net.peer.add_guest')}</Button>
          <Button onClick={() => setAdding('device')}>{t('net.peer.add_device')}</Button>
        </div>
      )}
      {task && <TaskProgress key={task.id} net={net} start={task} name={names.guest(task.vmid)} />}
      {adding === 'device' && (
        <FormDialog
          net={net}
          title={t('net.peer.add_device_title')}
          hint={t('net.peer.add_device_hint')}
          submit={t('net.server.submit')}
          op={() => ({ op: 'add_device', vps: vps.id, name: name.trim() })}
          onClose={() => setAdding(null)}
          onDone={(reply) => {
            if (reply.reply === 'device') setConfig({ name: name.trim(), text: reply.text });
            setName('');
          }}
        >
          <TextField label={t('net.peer.device_name')} value={name} onChange={setName} maxLength={60} />
        </FormDialog>
      )}
      {adding === 'guest' && (
        <FormDialog
          net={net}
          title={t('net.peer.add_guest_title')}
          hint={t('net.peer.add_guest_hint')}
          submit={t('net.peer.install')}
          op={() => ({ op: 'run_guest_task', vmid: Number(machine), task: { task: 'install_wireguard', vps: vps.id } })}
          onClose={() => setAdding(null)}
          onDone={(reply) => reply.reply === 'task' && setTask(reply.task)}
        >
          <GuestField value={machine} onChange={setMachine} containers />
        </FormDialog>
      )}
      {removing && (
        <ConfirmOp
          net={net}
          op={{ op: 'remove_peer', vps: vps.id, key: removing.key }}
          title={t('net.peer.remove_title', { name: nameOf(removing) })}
          text={t('net.peer.remove_text', { name: nameOf(removing) })}
          action={t('app.remove')}
          danger
          onClose={() => setRemoving(null)}
        />
      )}
      {config && <DeviceConfig {...config} onClose={() => setConfig(null)} />}
    </Card>
  );
}

function Contact({ seen, silent }: { seen: number | null; silent: boolean }) {
  const t = useT();
  if (seen == null) return <Status tone="off">{t('net.peer.never')}</Status>;
  const ago = serverNow() / 1000 - seen;
  if (!silent && ago < CONTACT_SECONDS) return <Status tone="on">{t('net.peer.connected')}</Status>;
  return <Status tone="off">{t('net.peer.silent', { time: fmt.duration(ago) })}</Status>;
}

/** Nome aceito pelo WireGuard como nome de túnel. */
const fileName = (name: string) => `${name.replace(/[^A-Za-z0-9_-]+/g, '-').slice(0, 15) || 'wireguard'}.conf`;

function DeviceConfig({ name, text, onClose }: { name: string; text: string; onClose: () => void }) {
  const t = useT();
  const area = useRef<HTMLTextAreaElement>(null);
  const [copied, setCopied] = useState<'copied' | 'copy_failed' | null>(null);
  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      setCopied('copied');
    } catch {
      area.current?.select();
      setCopied('copy_failed');
    }
  }
  function download() {
    const url = URL.createObjectURL(new Blob([text], { type: 'application/octet-stream' }));
    const link = document.createElement('a');
    link.href = url;
    link.download = fileName(name);
    link.click();
    URL.revokeObjectURL(url);
  }
  // Um Esc sem querer não pode apagar a única cópia.
  return (
    <Dialog title={t('net.peer.config_title', { name })} locked onCancel={onClose}>
      <p className="warn-text">{t('net.peer.config_once')}</p>
      <div className="stack">
        <Field label={t('net.peer.config_label')}>
          {(props) => <textarea {...props} ref={area} readOnly rows={10} value={text} />}
        </Field>
        <div className="actions">
          <Button onClick={() => void copy()}>{t('net.peer.copy')}</Button>
          <Button onClick={download}>{t('net.peer.download')}</Button>
        </div>
        <p role="status">{copied && t(`net.peer.${copied}`)}</p>
        <div className="dialog-actions">
          <Button variant="primary" onClick={onClose}>
            {t('net.peer.config_done')}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
