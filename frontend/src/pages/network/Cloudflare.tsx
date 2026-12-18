import { useState } from 'react';
import type { AccountView, TunnelPlace, TunnelView } from '../../api/network-types';
import { useT } from '../../i18n';
import { Button, Card, Field, Status } from '../../ui';
import { type LoadedNetwork, useLoadedNetwork } from './NetworkArea';
import { ConfirmOp, FormDialog, GuestField, TextField, useNames } from './parts';
import { RouteList } from './RouteList';
import { InstallTunnel, TunnelStatus } from './Tunnel';

export function Cloudflare() {
  const t = useT();
  const net = useLoadedNetwork();
  const [creating, setCreating] = useState(false);
  const { accounts, tunnels, editable } = net.view;
  return (
    <>
      <header className="page-head">
        <div>
          <h1>{t('net.cloudflare')}</h1>
          <p className="muted">{t('net.cf.intro')}</p>
        </div>
        {editable && accounts.length > 0 && (
          <Button variant="primary" onClick={() => setCreating(true)}>
            {t('net.cf.create_tunnel')}
          </Button>
        )}
      </header>
      {tunnels.map((tunnel) => (
        <TunnelCard key={`${tunnel.account} ${tunnel.tunnel}`} net={net} tunnel={tunnel} />
      ))}
      {accounts.length > 0 && tunnels.length === 0 && <p className="muted">{t('net.cf.no_tunnels')}</p>}
      <Accounts net={net} />
      {creating && <TunnelForm net={net} onClose={() => setCreating(false)} />}
    </>
  );
}

function Accounts({ net }: { net: LoadedNetwork }) {
  const t = useT();
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<AccountView | null>(null);
  const { accounts, editable } = net.view;
  return (
    <Card title={t('net.cf.accounts')}>
      {accounts.length === 0 && <p className="muted">{t('net.cf.no_accounts')}</p>}
      <ul className="list divided">
        {accounts.map((a) => (
          <li key={a.id} className="entry">
            <div>
              <div className="title-line">
                <span className="strong">{a.name}</span>
                {a.missing === null ? (
                  <Status tone="off">{t('net.cf.token_unchecked')}</Status>
                ) : a.missing.length > 0 ? (
                  <Status tone="warn">{t('net.cf.token_missing')}</Status>
                ) : (
                  <Status tone="on">{t('net.cf.token_ok')}</Status>
                )}
              </div>
              {a.missing != null && a.missing.length > 0 && (
                <>
                  <div className="muted">{t('net.cf.missing_hint')}</div>
                  <ul>
                    {a.missing.map((grant) => (
                      <li key={grant}>{t(`net.cf.grant.${grant}`)}</li>
                    ))}
                  </ul>
                </>
              )}
            </div>
            {editable && (
              <Button aria-label={t('net.peer.remove_named', { name: a.name })} onClick={() => setRemoving(a)}>
                {t('app.remove')}
              </Button>
            )}
          </li>
        ))}
      </ul>
      {editable && (
        <div className="actions">
          <Button onClick={() => setAdding(true)}>{t('net.cf.add_account')}</Button>
        </div>
      )}
      {adding && <AccountForm net={net} onClose={() => setAdding(false)} />}
      {removing && (
        <ConfirmOp
          net={net}
          op={{ op: 'remove_account', id: removing.id }}
          title={t('net.cf.remove_account', { name: removing.name })}
          text={t('net.cf.remove_account_text')}
          action={t('app.remove')}
          danger
          onClose={() => setRemoving(null)}
        />
      )}
    </Card>
  );
}

function AccountForm({ net, onClose }: { net: LoadedNetwork; onClose: () => void }) {
  const t = useT();
  const [name, setName] = useState('');
  const [account, setAccount] = useState('');
  const [token, setToken] = useState('');
  return (
    <FormDialog
      net={net}
      title={t('net.cf.add_account')}
      submit={t('net.server.submit')}
      op={() => ({ op: 'add_account', name: name.trim(), account: account.trim(), token: token.trim() })}
      onClose={onClose}
    >
      <TextField label={t('net.cf.account_name')} hint={t('net.cf.account_name_hint')} value={name} onChange={setName} maxLength={60} />
      <TextField label={t('net.cf.account_id')} hint={t('net.cf.account_id_hint')} value={account} onChange={setAccount} />
      <Field label={t('net.cf.token')} hint={t('net.cf.token_hint')}>
        {(props) => (
          <input {...props} type="password" autoComplete="new-password" required value={token} onChange={(e) => setToken(e.target.value)} />
        )}
      </Field>
    </FormDialog>
  );
}

function TunnelForm({ net, onClose }: { net: LoadedNetwork; onClose: () => void }) {
  const t = useT();
  const { accounts } = net.view;
  const [account, setAccount] = useState(String(accounts[0]?.id ?? ''));
  const [name, setName] = useState('');
  const [machine, setMachine] = useState('');
  return (
    <FormDialog
      net={net}
      title={t('net.cf.create_tunnel')}
      hint={t('net.cf.create_hint')}
      submit={t('net.cf.create_tunnel')}
      op={() => ({ op: 'create_tunnel', account: Number(account), name: name.trim(), vmid: machine ? Number(machine) : null })}
      onClose={onClose}
    >
      {accounts.length > 1 && (
        <Field label={t('net.cf.account')}>
          {(props) => (
            <select {...props} value={account} onChange={(e) => setAccount(e.target.value)}>
              {accounts.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.name}
                </option>
              ))}
            </select>
          )}
        </Field>
      )}
      <TextField label={t('net.cf.tunnel_name')} value={name} onChange={setName} maxLength={60} />
      <GuestField value={machine} onChange={setMachine} optional={t('net.cf.later')} />
    </FormDialog>
  );
}

function TunnelCard({ net, tunnel }: { net: LoadedNetwork; tunnel: TunnelView }) {
  const t = useT();
  const names = useNames(net.view);
  const [asking, setAsking] = useState<'adopt' | 'remove' | null>(null);
  const close = () => setAsking(null);
  const { id, name, place, state, routes } = tunnel;
  const { editable, accounts } = net.view;
  const where = place.kind === 'guest' ? names.guest(place.vmid) : '';
  return (
    <Card title={name} aside={<TunnelStatus state={state} />}>
      <div className="stack">
        <div>
          <p>{t(`net.cf.place_${place.kind}`, { name: where })}</p>
          {accounts.length > 1 && <p className="muted">{accounts.find((a) => a.id === tunnel.account)?.name}</p>}
          {state !== 'healthy' && <p className="muted">{t(`net.cf.help.${state}`)}</p>}
          {id === null && <p className="muted">{t('net.cf.found')}</p>}
        </div>
        <RouteList net={net} tunnel={tunnel} />
        {editable && (
          <div className="actions">
            {(id === null || place.kind === 'unknown') && <Button onClick={() => setAsking('adopt')}>{t('net.cf.adopt')}</Button>}
            <InstallTunnel net={net} tunnel={tunnel} />
            {id !== null && (
              <Button
                variant="danger"
                aria-label={t('net.cf.remove_tunnel_named', { name })}
                disabled={routes.length > 0}
                onClick={() => setAsking('remove')}
              >
                {t('net.cf.remove_tunnel')}
              </Button>
            )}
          </div>
        )}
        {editable && id !== null && routes.length > 0 && <p className="hint">{t('net.cf.remove_tunnel_hint')}</p>}
      </div>
      {asking === 'adopt' && <AdoptForm net={net} tunnel={tunnel} onClose={close} />}
      {asking === 'remove' && id !== null && (
        <ConfirmOp
          net={net}
          op={{ op: 'remove_tunnel', id }}
          title={t('net.cf.remove_tunnel_title', { name })}
          text={t('net.cf.remove_tunnel_text')}
          action={t('net.cf.remove_tunnel')}
          danger
          onClose={close}
        />
      )}
    </Card>
  );
}

function AdoptForm({ net, tunnel, onClose }: { net: LoadedNetwork; tunnel: TunnelView; onClose: () => void }) {
  const t = useT();
  const [machine, setMachine] = useState('');
  const place = (): TunnelPlace =>
    machine === 'host' || machine === 'unknown' ? { kind: machine } : { kind: 'guest', vmid: Number(machine) };
  return (
    <FormDialog
      net={net}
      title={t('net.cf.adopt_title', { name: tunnel.name })}
      hint={t('net.cf.adopt_hint')}
      submit={t('app.save')}
      op={() => ({ op: 'adopt_tunnel', account: tunnel.account, tunnel: tunnel.tunnel, place: place() })}
      onClose={onClose}
    >
      <GuestField
        value={machine}
        onChange={setMachine}
        extra={[
          { value: 'host', label: t('net.peer.host') },
          { value: 'unknown', label: t('net.cf.elsewhere') },
        ]}
      />
    </FormDialog>
  );
}
