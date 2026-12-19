import { type ReactNode, useEffect, useState } from 'react';
import { Link, NavLink, Outlet, useLocation, useMatch } from 'react-router';
import { guestPath } from './api/client';
import { useOverview } from './api/live';
import { useSession } from './api/session';
import { fmt } from './i18n/format';
import { useT } from './i18n';
import { AlertsMenu } from './layout/AlertsMenu';
import { Search } from './layout/Search';
import { isNetworkAlert } from './pages/alerts';
import { Icon, type IconName, LanguagePicker, Logo } from './ui';

const COLLAPSED = 'proxhaven.sidebar';

function Item({ to, icon, count, alert, children }: { to: string; icon: IconName; count?: string; alert?: number; children: ReactNode }) {
  return (
    <NavLink to={to} end={to === '/'} className="nav-item" title={typeof children === 'string' ? children : undefined}>
      <Icon name={icon} />
      <span className="label">{children}</span>
      {count && (
        <span className="count" aria-hidden="true">
          {count}
        </span>
      )}
      {alert != null && alert > 0 && (
        <span className="count alert" aria-hidden="true">
          {alert}
        </span>
      )}
    </NavLink>
  );
}

/** Duas letras do nome da conta, sem o domínio: `root@pam` vira `RO`. */
const initials = (userid: string) => userid.split('@')[0]!.slice(0, 2);

export function Layout() {
  const t = useT();
  const { me, changeLanguage, logout } = useSession();
  const { data, staleSince } = useOverview();
  const inMachines = useMatch('/machines/*');
  const { pathname } = useLocation();
  const [collapsed, setCollapsed] = useState(() => localStorage.getItem(COLLAPSED) === '1');
  const [searching, setSearching] = useState(false);
  const running = data?.guests.filter((g) => g.running).length ?? 0;
  const node = data?.nodes.length === 1 ? data.nodes[0] : null;
  const live = staleSince == null && data != null;
  const networkAlerts = data?.alerts.filter(isNetworkAlert).length ?? 0;

  function toggle() {
    setCollapsed((c) => {
      localStorage.setItem(COLLAPSED, c ? '0' : '1');
      return !c;
    });
  }

  // Ctrl K ou ⌘ K abre a busca de qualquer tela.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setSearching(true);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  // Cada tela começa do topo.
  useEffect(() => {
    window.scrollTo({ top: 0 });
  }, [pathname]);

  return (
    <div className={`app ${collapsed ? 'collapsed' : ''}`}>
      <a className="skip" href="#content">
        {t('app.skip')}
      </a>
      <aside className="sidebar">
        <div className="sidebar-top">
          <Link to="/" className="brand" aria-label="ProxHaven">
            <Logo size={28} />
            <span className="label">ProxHaven</span>
          </Link>
          <button type="button" className="icon-button ghost collapse" onClick={toggle} aria-label={t(collapsed ? 'nav.expand' : 'nav.collapse')} title={t(collapsed ? 'nav.expand' : 'nav.collapse')}>
            <Icon name="panel" />
          </button>
        </div>
        <p className="nav-section" aria-hidden="true">
          {t('nav.section')}
        </p>
        <nav aria-label={t('nav.label')}>
          <Item to="/" icon="home">
            {t('nav.home')}
          </Item>
          <Item to="/machines" icon="machines" count={data && data.guests.length > 0 ? `${running}/${data.guests.length}` : undefined}>
            {t('nav.machines')}
          </Item>
          {data && data.guests.length > 0 && (
            <ul className={`nav-guests ${inMachines ? 'open' : ''}`}>
              {data.guests.map((g) => (
                <li key={guestPath(g)}>
                  <NavLink to={`/machines/${guestPath(g)}`}>
                    <span className={`dot ${g.running ? 'on' : ''}`} aria-hidden="true" />
                    <span className="ellipsis">{g.name}</span>
                    <span className="sr-only">{t(g.running ? 'guest.running' : 'guest.stopped')}</span>
                  </NavLink>
                </li>
              ))}
            </ul>
          )}
          {me.capabilities.admin && (
            <Item to="/network" icon="network" alert={networkAlerts}>
              {t('nav.network')}
            </Item>
          )}
          {me.capabilities.admin && (
            <Item to="/server" icon="server">
              {t('nav.server')}
            </Item>
          )}
        </nav>
        {data && data.nodes.length > 0 && (
          <>
            <p className="nav-section" aria-hidden="true">
              {t('nav.servers')}
            </p>
            <ul className="servers" aria-label={t('nav.servers')}>
              {data.nodes.map((n) => (
                <li key={n.name} title={`${n.name} · Proxmox VE ${n.version}`}>
                  <span className={`dot ${n.online ? (live ? 'live' : 'on') : ''}`} aria-hidden="true" />
                  <span className="label ellipsis">{n.name}</span>
                  <span className="sr-only">{t(n.online ? 'nav.live' : 'home.offline')}</span>
                  <span className="label version">{n.version}</span>
                </li>
              ))}
            </ul>
          </>
        )}
        <div className="sidebar-foot">
          <div className="account">
            <span className="avatar" aria-hidden="true">
              {initials(me.userid)}
            </span>
            <Link to="/account" className="label who" title={t('nav.account')}>
              <span className="ellipsis strong">{me.userid}</span>
              <span className="ellipsis muted">{t(me.capabilities.admin ? 'nav.role_admin' : 'nav.role_user')}</span>
            </Link>
            <button type="button" className="icon-button ghost" onClick={logout} aria-label={t('nav.logout')} title={t('nav.logout')}>
              <Icon name="logout" />
            </button>
          </div>
        </div>
      </aside>
      <div className="main-col">
        <header className="topbar">
          <Link to="/" className="brand mobile-only" aria-label="ProxHaven">
            <Logo size={28} />
          </Link>
          <button type="button" className="search-trigger" onClick={() => setSearching(true)} aria-keyshortcuts="Control+K Meta+K">
            <Icon name="search" />
            <span className="label">{t('nav.search_hint')}</span>
            <kbd aria-hidden="true">{'Ctrl K'}</kbd>
          </button>
          <p className="where">
            <span className={`dot ${live ? 'live' : ''}`} aria-hidden="true" />
            <span className="ellipsis">
              {staleSince == null ? t('nav.live') : t('nav.stale')}
              {node && ` · ${node.name} · Proxmox VE ${node.version}`}
            </span>
          </p>
          <div className="topbar-tools">
            <AlertsMenu alerts={data?.alerts ?? []} />
            <LanguagePicker onChange={changeLanguage} />
            <button type="button" className="icon-button mobile-only" onClick={logout} aria-label={t('nav.logout')} title={t('nav.logout')}>
              <Icon name="logout" />
            </button>
          </div>
        </header>
        <main id="content" tabIndex={-1}>
          {staleSince != null && (
            <p className="notice warn" role="status">
              {t('home.stale', { time: fmt.time(staleSince) })}
            </p>
          )}
          <Outlet />
        </main>
      </div>
      {searching && <Search onClose={() => setSearching(false)} />}
    </div>
  );
}
