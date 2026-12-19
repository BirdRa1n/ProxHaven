import { type FormEvent, useCallback, useEffect, useState } from 'react';
import { serverNow } from '../../api/client';
import { useAction, usePolled } from '../../api/polled';
import { isCode, tools } from '../../api/tools';
import type { HostInterface, HostNet, HostNetOp, V4, V6 } from '../../api/tools-types';
import { useT } from '../../i18n';
import { Badge, Button, Card, Dialog, Field, Loading, Problem, Status } from '../../ui';

/** Com uma mudança em teste, a tela acompanha de perto. */
const REFRESH_MS = { still: 30_000, trying: 4_000 };

/** Interfaces de rede do servidor. Toda mudança volta sozinha se ninguém confirmar. */
export function HostNetwork() {
  const t = useT();
  const [trying, setTrying] = useState(false);
  const { data, error, reload, set } = usePolled(
    useCallback((options) => tools.hostNet({ op: 'show' }, options), []),
    trying ? REFRESH_MS.trying : REFRESH_MS.still,
  );
  const [editing, setEditing] = useState<string | null>(null);
  useEffect(() => setTrying(data?.undo_at != null), [data]);

  if (!data) return error == null ? <Loading /> : <Problem error={error} onRetry={() => void reload()} />;
  const edited = data.interfaces.find((i) => i.name === editing);
  const blocked = data.undo_at != null || data.pending_elsewhere;
  return (
    <>
      {data.undo_at != null && <Trying net={data} undoAt={data.undo_at} onChange={set} onOver={() => void reload(true)} />}
      {error != null && <Problem error={error} title={trying ? t('hostnet.waiting') : undefined} onRetry={() => void reload()} />}
      {data.pending_elsewhere && <p className="notice warn">{t('hostnet.pending_elsewhere')}</p>}
      <p className="muted">{t('hostnet.intro')}</p>
      {data.interfaces.map((i) => (
        <Interface key={i.name} value={i} blocked={blocked} onEdit={() => setEditing(i.name)} />
      ))}
      {data.interfaces.length === 0 && <p className="notice">{t('hostnet.empty')}</p>}
      {edited && (
        <Edit
          net={data}
          value={edited}
          onClose={() => setEditing(null)}
          onDone={(net) => {
            setEditing(null);
            set(net);
          }}
          // Trocar o endereço pode derrubar a conexão antes da resposta: a releitura mostra o que houve.
          onLost={() => {
            setEditing(null);
            setTrying(true);
            void reload(true);
          }}
        />
      )}
    </>
  );
}

function Interface({ value: i, blocked, onEdit }: { value: HostInterface; blocked: boolean; onEdit: () => void }) {
  const t = useT();
  const mode = (v: V4 | V6 | null) =>
    v == null ? t('hostnet.mode.custom') : v.mode === 'static' ? `${t('hostnet.mode.static')} · ${v.address}` : t(`hostnet.mode.${v.mode}`);
  const gateway = (v: V4 | V6 | null) => (v?.mode === 'static' ? v.gateway : null);
  const editable = i.v4 != null && i.v6 != null;
  return (
    <Card
      title={i.name}
      icon="network"
      aside={
        <div className="title-line">
          {i.main && <Status tone="warn">{t('hostnet.main')}</Status>}
          <Badge on={i.up}>{t(i.up ? 'usage.up' : 'usage.down')}</Badge>
          {editable && (
            <Button disabled={blocked} onClick={onEdit} aria-label={t('hostnet.edit_name', { name: i.name })}>
              {t('hostnet.edit')}
            </Button>
          )}
        </div>
      }
    >
      <dl className="facts">
        <div>
          <dt>{t('hostnet.kind')}</dt>
          <dd>{t(`hostnet.kinds.${i.kind}`, { defaultValue: i.kind })}</dd>
        </div>
        {i.ports.length > 0 && (
          <div>
            <dt>{t('hostnet.ports')}</dt>
            <dd>{i.ports.join(', ')}</dd>
          </div>
        )}
        <div>
          <dt>{t('hostnet.at_boot')}</dt>
          <dd>{t(i.enabled ? 'app.yes' : 'app.no')}</dd>
        </div>
        {([['IPv4', i.v4], ['IPv6', i.v6]] as const).map(([name, v]) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd>
              {mode(v)}
              {gateway(v) && <span className="sub">{t('hostnet.via', { gateway: gateway(v) })}</span>}
            </dd>
          </div>
        ))}
        <div>
          <dt>{t('hostnet.addresses')}</dt>
          <dd>{i.addresses.length > 0 ? i.addresses.join(', ') : t('usage.no_address')}</dd>
        </div>
      </dl>
      {!editable && <p className="muted after">{t('hostnet.custom_hint')}</p>}
    </Card>
  );
}

/** Contagem até a volta automática, com confirmar e desfazer. */
function Trying({ net, undoAt, onChange, onOver }: { net: HostNet; undoAt: number; onChange: (net: HostNet) => void; onOver: () => void }) {
  const t = useT();
  const { busy, error, run } = useAction();
  const left = useCallback(() => Math.max(0, Math.ceil(undoAt - serverNow() / 1000)), [undoAt]);
  const [seconds, setSeconds] = useState(left);
  useEffect(() => {
    const timer = setInterval(() => setSeconds(left()), 500);
    return () => clearInterval(timer);
  }, [left]);
  const send = (op: 'confirm' | 'undo') => run(async () => onChange(await tools.hostNet({ op })));
  const own = net.interfaces.find((i) => i.name === net.trying)?.v4;
  const address = own?.mode === 'static' ? own.address.split('/')[0]! : null;
  return (
    <div className="notice warn trying">
      <p className="strong" role="timer">
        {seconds > 0 ? t('hostnet.trying', { name: net.trying, count: seconds }) : t('hostnet.undoing')}
      </p>
      <p>{t('hostnet.trying_hint')}</p>
      {address && address !== location.hostname && <p>{t('hostnet.new_address', { url: `https://${address}:${location.port || 8787}` })}</p>}
      <div className="actions">
        <Button variant="primary" disabled={busy || seconds === 0} onClick={() => void send('confirm')}>
          {t('hostnet.confirm')}
        </Button>
        <Button disabled={busy} onClick={() => void send('undo')}>
          {t('hostnet.undo')}
        </Button>
      </div>
      {busy && (
        <p className="muted" role="status">
          {t('app.working')}
        </p>
      )}
      {error != null && <Problem error={error} onRetry={isCode(error, 'hostnet.expired') ? onOver : undefined} />}
    </div>
  );
}

interface EditProps {
  net: HostNet;
  value: HostInterface;
  onClose: () => void;
  onDone: (net: HostNet) => void;
  onLost: () => void;
}

interface Version {
  mode: V6['mode'];
  address: string;
  gateway: string;
}

const version = (v: V4 | V6 | null): Version =>
  v?.mode === 'static' ? { mode: 'static', address: v.address, gateway: v.gateway ?? '' } : { mode: v?.mode ?? 'off', address: '', gateway: '' };

const answer = ({ mode, address, gateway }: Version): V6 =>
  mode === 'static' ? { mode, address: address.trim(), gateway: gateway.trim() || null } : { mode };

function Edit({ net, value, onClose, onDone, onLost }: EditProps) {
  const t = useT();
  const [enabled, setEnabled] = useState(value.enabled);
  const [v4, setV4] = useState(() => version(value.v4));
  const [v6, setV6] = useState(() => version(value.v6));
  const { busy, error, run } = useAction();

  async function submit(event: FormEvent) {
    event.preventDefault();
    const op: HostNetOp = { op: 'apply', revision: net.revision, name: value.name, enabled, v4: answer(v4) as V4, v6: answer(v6) };
    await run(async () => {
      try {
        onDone(await tools.hostNet(op));
      } catch (problem) {
        if (!isCode(problem, 'offline')) throw problem;
        onLost();
      }
    });
  }

  return (
    <Dialog title={t('hostnet.edit_name', { name: value.name })} locked={busy} onCancel={onClose}>
      <form onSubmit={(e) => void submit(e)}>
        {value.main && <p className="notice warn">{t('hostnet.main_warning')}</p>}
        <label className="check">
          <input type="checkbox" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} />
          {t('hostnet.enabled')}
        </label>
        {enabled && (
          <>
            <Address name="IPv4" modes={['dhcp', 'static', 'off']} example="192.168.1.10/24" gateway="192.168.1.1" value={v4} onChange={setV4} />
            <Address name="IPv6" modes={['auto', 'dhcp', 'static', 'off']} example="fd00::10/64" gateway="fd00::1" value={v6} onChange={setV6} />
            {value.v4?.mode === 'static' && v4.mode === 'dhcp' && <p className="notice warn">{t('hostnet.dhcp_warning')}</p>}
          </>
        )}
        <p className="hint">{t('hostnet.safety')}</p>
        {error != null && <Problem error={error} />}
        {busy && (
          <p className="muted" role="status">
            {t('app.working')}
          </p>
        )}
        <div className="dialog-actions">
          <Button onClick={onClose} disabled={busy}>
            {t('app.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={busy}>
            {t('hostnet.apply')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function Address({ name, modes, example, gateway, value, onChange }: { name: string; modes: V6['mode'][]; example: string; gateway: string; value: Version; onChange: (value: Version) => void }) {
  const t = useT();
  return (
    <fieldset>
      <Field label={name}>
        {(props) => (
          <select {...props} value={value.mode} onChange={(e) => onChange({ ...value, mode: e.target.value as V6['mode'] })}>
            {modes.map((mode) => (
              <option key={mode} value={mode}>
                {t(`hostnet.mode.${mode}`)}
              </option>
            ))}
          </select>
        )}
      </Field>
      {value.mode === 'static' && (
        <div className="pair">
          <Field label={t('hostnet.address_of', { name })} hint={t('hostnet.example', { value: example })}>
            {(props) => <input {...props} value={value.address} onChange={(e) => onChange({ ...value, address: e.target.value })} pattern="[0-9a-fA-F.:]+\/[0-9]{1,3}" spellCheck={false} autoCapitalize="none" required />}
          </Field>
          <Field label={t('hostnet.gateway_of', { name })} hint={t('hostnet.optional_example', { value: gateway })}>
            {(props) => <input {...props} value={value.gateway} onChange={(e) => onChange({ ...value, gateway: e.target.value })} pattern="[0-9a-fA-F.:]+" spellCheck={false} autoCapitalize="none" />}
          </Field>
        </div>
      )}
    </fieldset>
  );
}
