import { useState } from 'react';
import { Link, useNavigate } from 'react-router';
import type { VpsState, VpsView } from '../../api/network-types';
import { useT } from '../../i18n';
import { Button, Card, Field, Status, type Tone } from '../../ui';
import { type LoadedNetwork, useLoadedNetwork } from './NetworkArea';
import { FormDialog, PortField, TextField } from './parts';

export const VPS_TONES: Record<VpsState, Tone> = {
  untrusted: 'warn', no_wireguard: 'warn', not_connected: 'warn', ready: 'on', no_answer: 'warn', host_key_changed: 'bad', denied: 'bad',
};

export function Vps() {
  const t = useT();
  const net = useLoadedNetwork();
  const [adding, setAdding] = useState(false);
  return (
    <>
      <header className="page-head">
        <div>
          <h1>{t('net.vps')}</h1>
          <p className="muted">{t('net.server.intro')}</p>
        </div>
        {net.view.editable && (
          <Button variant="primary" onClick={() => setAdding(true)}>
            {t('net.server.add')}
          </Button>
        )}
      </header>
      {net.view.vps.length === 0 && <p className="muted">{t('net.server.none')}</p>}
      <div className="row">
        {net.view.vps.map((v) => (
          <Summary key={v.id} vps={v} />
        ))}
      </div>
      {adding && <VpsForm net={net} onClose={() => setAdding(false)} />}
    </>
  );
}

function Summary({ vps }: { vps: VpsView }) {
  const t = useT();
  return (
    <Card title={vps.name} aside={<Status tone={VPS_TONES[vps.state]}>{t(`net.server.state.${vps.state}`)}</Status>}>
      <p>{vps.address ?? vps.host}</p>
      <p className="muted">{t('net.server.peers', { count: vps.peers.length })}</p>
      <div className="actions">
        <Link className="button secondary" to={`/network/vps/${vps.id}`}>
          {t('net.server.open', { name: vps.name })}
        </Link>
      </div>
    </Card>
  );
}

function VpsForm({ net, onClose }: { net: LoadedNetwork; onClose: () => void }) {
  const t = useT();
  const navigate = useNavigate();
  const [name, setName] = useState('');
  const [host, setHost] = useState('');
  const [port, setPort] = useState('22');
  const [user, setUser] = useState('root');
  const [key, setKey] = useState('');
  const known = net.view.vps.map((v) => v.id);
  return (
    <FormDialog
      net={net}
      title={t('net.server.add')}
      submit={t('net.server.submit')}
      op={() => ({ op: 'add_vps', name: name.trim(), host: host.trim(), port: Number(port), user: user.trim(), key })}
      onClose={onClose}
      onDone={(reply) => {
        // O próximo passo, confirmar a identidade, fica na tela da VPS.
        const added = reply.reply !== 'task' && reply.view.vps.find((v) => !known.includes(v.id));
        if (added) void navigate(`/network/vps/${added.id}`);
      }}
    >
      <TextField label={t('net.server.name')} value={name} onChange={setName} maxLength={60} />
      <TextField label={t('net.server.host')} hint={t('net.server.host_hint')} value={host} onChange={setHost} maxLength={253} />
      <div className="pair">
        <TextField label={t('net.server.user')} value={user} onChange={setUser} maxLength={32} />
        <PortField label={t('net.server.ssh_port')} value={port} onChange={setPort} />
      </div>
      <Field label={t('net.server.key')} hint={t('net.server.key_hint')}>
        {(props) => (
          <textarea {...props} required value={key} onChange={(e) => setKey(e.target.value)} autoComplete="off" autoCapitalize="none" spellCheck={false} />
        )}
      </Field>
    </FormDialog>
  );
}
