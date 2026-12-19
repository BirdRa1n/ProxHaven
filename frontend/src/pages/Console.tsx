import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useParams } from 'react-router';
import { api, guestPath } from '../api/client';
import { useOverview } from '../api/live';
import type { ConsoleGrant, GuestRef } from '../api/types';
import type { ConsoleHandle } from '../console/protocol';
import { useT } from '../i18n';
import { Button, Problem } from '../ui';
import { isGuestKind } from './guestKind';
import { Removed } from './Removed';

export function Console() {
  const { node = '', kind = '', vmid = '' } = useParams();
  if (!isGuestKind(kind) || !/^\d+$/.test(vmid)) return <Removed />;
  return <ConsoleView key={`${node}/${kind}/${vmid}`} node={node} kind={kind} vmid={Number(vmid)} />;
}

type Status = 'connecting' | 'connected' | 'lost';

function socketUrl(id: string) {
  const scheme = location.protocol === 'http:' ? 'ws' : 'wss';
  return `${scheme}://${location.host}/api/console/${encodeURIComponent(id)}`;
}

// Cada programa de console é baixado só quando usado.
const load = (type: 'term' | 'vnc') => (type === 'term' ? import('../console/term') : import('../console/vnc'));

/** `ask` pede o acesso e precisa ser estável, com `useCallback`. */
export function useConsole(type: 'term' | 'vnc', ask: () => Promise<ConsoleGrant>) {
  const target = useRef<HTMLDivElement>(null);
  const [handle, setHandle] = useState<ConsoleHandle | null>(null);
  const [status, setStatus] = useState<Status>('connecting');
  const [error, setError] = useState<unknown>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let current = true;
    let opened: ConsoleHandle | null = null;
    const element = target.current!;
    const connect = async () => {
      // O acesso vale por poucos segundos: o programa é baixado antes de pedi-lo.
      const module = await load(type);
      if (!current) return;
      const grant = await ask();
      if (!current) return;
      opened = module.open(element, {
        url: socketUrl(grant.id),
        password: grant.password,
        onOpen: () => setStatus('connected'),
        onClose: () => setStatus('lost'),
      });
      setHandle(opened);
    };
    connect().catch((problem: unknown) => {
      if (!current) return;
      setError(problem);
      setStatus('lost');
    });
    return () => {
      current = false;
      opened?.close();
      element.replaceChildren();
    };
  }, [type, ask, attempt]);

  const reconnect = () => {
    setStatus('connecting');
    setError(null);
    setHandle(null);
    setAttempt((n) => n + 1);
  };
  return { target, handle, status, error, reconnect };
}

function ConsoleView(guest: GuestRef) {
  const t = useT();
  const { node, kind, vmid } = guest;
  const { data } = useOverview();
  const { target, handle, status, error, reconnect } = useConsole(
    kind === 'lxc' ? 'term' : 'vnc',
    useCallback(() => api.console({ node, kind, vmid }), [node, kind, vmid]),
  );
  const name = data?.guests.find((g) => g.node === node && g.vmid === vmid)?.name ?? String(vmid);
  return (
    <>
      <header className="page-head">
        <div>
          <h1>{t('console.title', { name })}</h1>
          <p className="muted" role="status">
            {t(`console.${status}`)}
          </p>
        </div>
        {status === 'connected' && handle?.sendCtrlAltDel && (
          <Button onClick={handle.sendCtrlAltDel}>{t('console.cad')}</Button>
        )}
        {status === 'lost' && (
          <Button variant="primary" onClick={reconnect}>
            {t('console.reconnect')}
          </Button>
        )}
        <Link className="button" to={`/machines/${guestPath(guest)}`}>
          {t('console.back')}
        </Link>
      </header>
      {error != null && <Problem error={error} />}
      <div className="console">
        <div ref={target} />
      </div>
    </>
  );
}
