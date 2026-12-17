import { Link, NavLink, Outlet, useMatch, useOutletContext } from 'react-router';
import { type Network, useNetwork } from '../../api/network';
import type { NetworkView } from '../../api/network-types';
import { useSession } from '../../api/session';
import { useT } from '../../i18n';
import { fmt } from '../../i18n/format';
import { Loading, Problem } from '../../ui';

export type LoadedNetwork = Network & { view: NetworkView };

/** Rede já carregada, para as telas dentro de `NetworkArea`. */
export const useLoadedNetwork = () => useOutletContext<LoadedNetwork>();

export function NetworkArea() {
  const t = useT();
  const { me } = useSession();
  if (!me.capabilities.admin) {
    return (
      <>
        <h1>{t('nav.network')}</h1>
        <p className="notice">{t('net.admin_only')}</p>
      </>
    );
  }
  return <Content />;
}

function Content() {
  const t = useT();
  const net = useNetwork();
  const inTakeover = useMatch('/network/takeover');
  const { view, error, readAt } = net;
  const switching = view && view.takeover.stage.stage !== 'not_needed';
  return (
    <>
      <nav className="tabs" aria-label={t('nav.network')}>
        <NavLink to="/network/ports">{t('net.ports')}</NavLink>
        <NavLink to="/network/vps">{t('net.vps')}</NavLink>
        <NavLink to="/network/cloudflare">{t('net.cloudflare')}</NavLink>
        {(switching || inTakeover) && <NavLink to="/network/takeover">{t('net.takeover')}</NavLink>}
      </nav>
      {!view && (error ? <Problem error={error} onRetry={() => void net.reload()} /> : <Loading />)}
      {view && (
        <>
          {error != null && (
            <p className="notice warn" role="status">
              {t('net.old_data', { time: fmt.time(readAt) })}
            </p>
          )}
          {!inTakeover && <Owner view={view} />}
          <Outlet context={net} />
        </>
      )}
    </>
  );
}

/** Avisa quando o ProxHaven não é o único dono da rede. */
function Owner({ view }: { view: NetworkView }) {
  const t = useT();
  const halfway = view.takeover.stage.stage === 'stopped';
  if (!view.editable) {
    return (
      <div className="notice warn">
        <p>{t(halfway ? 'net.read_only_halfway' : 'net.read_only')}</p>
        <Link to="/network/takeover">{t(halfway ? 'net.read_only_link_halfway' : 'net.read_only_link')}</Link>
      </div>
    );
  }
  if (view.issues.some((i) => i.code === 'legacy_running')) {
    return (
      <div className="notice warn">
        <p>{t('net.legacy_running')}</p>
        <Link to="/network/takeover">{t('net.legacy_running_link')}</Link>
      </div>
    );
  }
  return null;
}
