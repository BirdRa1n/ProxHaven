import type { ReactNode } from 'react';
import { Link, NavLink, Outlet, useMatch } from 'react-router';
import { guestPath } from './api/client';
import { useOverview } from './api/live';
import { useSession } from './api/session';
import { fmt } from './i18n/format';
import { useT } from './i18n';
import { Button, LanguagePicker, Logo } from './ui';

const ICONS = {
  home: 'M4 13h6V4H4zM14 20h6v-9h-6zM4 20h6v-3H4zM14 4v3h6V4z',
  machines: 'M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01',
  network: 'M12 3v6M5 21v-5h14v5M12 9v7M9 3h6v6H9zM3 21h4M17 21h4',
};

function Item({ to, icon, count, children }: { to: string; icon: keyof typeof ICONS; count?: string; children: ReactNode }) {
  return (
    <NavLink to={to} end={to === '/'} className="nav-item">
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d={ICONS[icon]} />
      </svg>
      {children}
      {count && (
        <span className="count" aria-hidden="true">
          {count}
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
  const running = data?.guests.filter((g) => g.running).length ?? 0;
  const node = data?.nodes.length === 1 ? data.nodes[0] : null;
  return (
    <div className="app">
      <a className="skip" href="#content">
        {t('app.skip')}
      </a>
      <div className="shell">
        <div className="sidebar">
          <Link to="/" className="brand">
            <Logo />
            <span>ProxHaven</span>
          </Link>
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
              <Item to="/network" icon="network">
                {t('nav.network')}
              </Item>
            )}
          </nav>
          <div className="sidebar-foot">
            <div className="account">
              <span className="avatar" aria-hidden="true">
                {initials(me.userid)}
              </span>
              <span className="ellipsis strong" style={{ flex: 1 }}>
                {me.userid}
              </span>
              <Button onClick={logout}>{t('nav.logout')}</Button>
            </div>
          </div>
        </div>
        <div className="main-col">
          <div className="topbar">
            <p className="where">
              <span className={`dot ${staleSince == null && data ? 'live' : ''}`} aria-hidden="true" />
              <span className="ellipsis">
                {staleSince == null ? t('nav.live') : t('nav.stale')}
                {node && ` · ${node.name} · Proxmox VE ${node.version}`}
              </span>
            </p>
            <LanguagePicker onChange={changeLanguage} />
          </div>
          <main id="content" tabIndex={-1}>
            {staleSince != null && (
              <p className="notice warn" role="status">
                {t('home.stale', { time: fmt.time(staleSince) })}
              </p>
            )}
            <Outlet />
          </main>
        </div>
      </div>
    </div>
  );
}
