import { useCallback, useState } from 'react';
import { NavLink, Outlet, useLocation } from 'react-router';
import { api } from '../../api/client';
import { useOverview } from '../../api/live';
import { useSession } from '../../api/session';
import { FileManager } from '../../files/FileManager';
import { useT } from '../../i18n';
import { Button, Loading, Problem, Segmented } from '../../ui';
import { useConsole } from '../Console';
import { UsageCards } from '../Usage';

/** Telas do próprio servidor. Fora o uso, todas exigem `root@pam`. */
export function ServerArea() {
  const t = useT();
  const { me } = useSession();
  const { admin, root } = me.capabilities;
  const { pathname } = useLocation();
  const allowed = root || (admin && pathname.startsWith('/server/usage'));
  return (
    <>
      <header className="page-head">
        <div>
          <h1>{t('nav.server')}</h1>
          <p className="muted">{t('server.intro')}</p>
        </div>
      </header>
      {admin && (
        <nav className="tabs" aria-label={t('nav.server')}>
          <NavLink to="/server/usage">{t('server.usage')}</NavLink>
          {root && (
            <>
              <NavLink to="/server/terminal">{t('server.terminal')}</NavLink>
              <NavLink to="/server/files">{t('server.files')}</NavLink>
              <NavLink to="/server/interfaces">{t('server.interfaces')}</NavLink>
            </>
          )}
        </nav>
      )}
      {allowed ? <Outlet /> : <p className="notice">{t(admin ? 'errors.tools.root_only' : 'server.admin_only')}</p>}
      {admin && !root && <p className="muted">{t('server.root_hint')}</p>}
    </>
  );
}

export const ServerUsage = () => <UsageCards place="host" />;
export const ServerFiles = () => <FileManager place="host" />;

export function ServerTerminal() {
  const t = useT();
  const { data } = useOverview();
  const [chosen, setChosen] = useState<string | null>(null);
  if (!data) return <Loading />;
  const nodes = data.nodes.filter((n) => n.online).map((n) => n.name);
  const node = chosen ?? nodes[0];
  if (!node) return <p className="notice">{t('home.offline')}</p>;
  return (
    <>
      {nodes.length > 1 && (
        <Segmented label={t('nav.servers')} value={node} options={nodes.map((n) => ({ value: n, label: n }))} onChange={setChosen} />
      )}
      <NodeTerminal key={node} node={node} />
    </>
  );
}

function NodeTerminal({ node }: { node: string }) {
  const t = useT();
  const { target, status, error, reconnect } = useConsole(
    'term',
    useCallback(() => api.nodeConsole(node), [node]),
  );
  return (
    <>
      <div className="title-line">
        <p className="muted grow" role="status">
          {`${node} · ${t(`console.${status}`)}`}
        </p>
        {status === 'lost' && (
          <Button variant="primary" onClick={reconnect}>
            {t('console.reconnect')}
          </Button>
        )}
        <Button onClick={() => void target.current?.parentElement?.requestFullscreen()}>{t('server.full_screen')}</Button>
      </div>
      {error != null && <Problem error={error} />}
      <div className="console tall">
        <div ref={target} />
      </div>
    </>
  );
}
