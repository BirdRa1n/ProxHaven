import { useState } from 'react';
import type { ForwardView, NetIssue, Seen } from '../../api/network-types';
import { useT } from '../../i18n';
import { Button, Status, type Tone } from '../../ui';
import type { LoadedNetwork } from './NetworkArea';
import { ConfirmOp, OpButton, useNames } from './parts';
import { PortForm } from './PortForm';

const TONES: Record<Seen, Tone> = { active: 'on', partial: 'warn', missing: 'bad', disabled: 'off', no_answer: 'warn' };

/** Estado do caminho inteiro. Sem resposta de uma ponta, não se sabe se a porta funciona. */
function stateOf({ on_vps, on_host }: ForwardView): Seen {
  if (on_vps === 'no_answer' || on_host === 'no_answer') return 'no_answer';
  return on_host === null || on_host === on_vps ? on_vps : 'partial';
}

export function ForwardList({ net, forwards, showVps }: { net: LoadedNetwork; forwards: ForwardView[]; showVps?: boolean }) {
  const t = useT();
  const names = useNames(net.view);
  const [editing, setEditing] = useState<ForwardView | null>(null);
  const [removing, setRemoving] = useState<ForwardView | null>(null);
  return (
    <>
      {forwards.length === 0 && <p className="muted">{t('net.port.none')}</p>}
      <ul className="list divided">
        {forwards.map((f) => (
          <li key={f.id} className="entry">
            <Row net={net} forward={f} showVps={showVps} />
            {net.view.editable && (
              <div className="actions">
                {['partial', 'missing'].includes(stateOf(f)) && (
                  <OpButton net={net} op={{ op: 'reapply', vps: f.vps }} label={t('net.port.reapply_named', { port: f.port })}>
                    {t('net.port.reapply')}
                  </OpButton>
                )}
                <Button aria-label={t('net.port.edit_named', { port: f.port })} onClick={() => setEditing(f)}>
                  {t('net.port.edit')}
                </Button>
                <Button aria-label={t('net.port.remove_named', { port: f.port })} onClick={() => setRemoving(f)}>
                  {t('app.remove')}
                </Button>
              </div>
            )}
          </li>
        ))}
      </ul>
      {editing && <PortForm net={net} forward={editing} onClose={() => setEditing(null)} />}
      {removing && (
        <ConfirmOp
          net={net}
          op={{ op: 'remove_forward', id: removing.id }}
          title={t('net.port.remove_title', {
            port: removing.port,
            protocol: t(`protocol.${removing.protocol}`),
            target: names.target(removing.target),
          })}
          text={t('net.port.remove_text')}
          action={t('app.remove')}
          danger
          onClose={() => setRemoving(null)}
        />
      )}
    </>
  );
}

function Row({ net, forward: f, showVps }: { net: LoadedNetwork; forward: ForwardView; showVps?: boolean }) {
  const t = useT();
  const names = useNames(net.view);
  const state = stateOf(f);
  const where = (seen: Seen) => t(`net.where.${seen}`);
  return (
    <div>
      <div className="title-line">
        <span className="strong">
          {t('net.port.line', {
            port: f.port,
            protocol: t(`protocol.${f.protocol}`),
            target: names.target(f.target),
            target_port: f.target_port,
          })}
        </span>
        <Status tone={TONES[state]}>{t(`net.seen.${state}`)}</Status>
      </div>
      {f.description && <div>{f.description}</div>}
      <div className="muted">
        {showVps && `${names.vps(f.vps)}. `}
        {t('net.port.via', { address: f.address, path: t(`net.port.path_${f.path}`) })}
      </div>
      {(state === 'partial' || state === 'missing' || state === 'no_answer') && (
        <>
          <div>
            {f.on_host === null
              ? t('net.on_vps', { vps: where(f.on_vps) })
              : t('net.on_both', { vps: where(f.on_vps), host: where(f.on_host) })}
          </div>
          <div className="muted">{t(`net.seen_help.${state}`)}</div>
        </>
      )}
      {state === 'active' && (
        <div className={f.reach === 'closed' ? 'warn-text' : 'muted'}>{t(`net.reach.${f.reach}`, { port: f.port })}</div>
      )}
      {net.view.issues.map((issue) => (
        <AddressIssue key={JSON.stringify(issue)} issue={issue} forward={f} guestName={names.guest} />
      ))}
    </div>
  );
}

function AddressIssue({ issue, forward, guestName }: { issue: NetIssue; forward: ForwardView; guestName: (vmid: number) => string }) {
  const t = useT();
  if (issue.code !== 'address_taken' && issue.code !== 'address_outside_lan') return null;
  if (issue.forward !== forward.id) return null;
  const name = 'vmid' in issue && issue.vmid != null ? guestName(issue.vmid) : t('net.issue.other');
  return <div className="warn-text">{t(`net.issue.${issue.code}`, { address: forward.address, name })}</div>;
}
