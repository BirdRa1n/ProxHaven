import type { ReactNode } from 'react';
import { NavLink, useParams } from 'react-router';
import { guestPath } from '../api/client';
import { useOverview } from '../api/live';
import { useSession } from '../api/session';
import type { GuestRow } from '../api/types';
import { useT } from '../i18n';
import { Badge, Loading } from '../ui';
import { Removed } from './Removed';

/** Telas de um container. Nas VMs não há como entrar nos arquivos. */
export function GuestTabs({ guest }: { guest: Pick<GuestRow, 'node' | 'kind' | 'vmid' | 'template'> }) {
  const t = useT();
  const { me } = useSession();
  if (!me.capabilities.admin || guest.kind !== 'lxc' || guest.template) return null;
  const path = `/machines/${guestPath(guest)}`;
  return (
    <nav className="tabs" aria-label={t('guest.tabs')}>
      <NavLink to={path} end>
        {t('guest.overview')}
      </NavLink>
      <NavLink to={`${path}/files`}>{t('files.title')}</NavLink>
      <NavLink to={`${path}/docker`}>{t('docker.title')}</NavLink>
    </nav>
  );
}

/** Cabeçalho comum às telas que precisam do container ligado. */
export function GuestArea({ children }: { children: (guest: GuestRow) => ReactNode }) {
  const t = useT();
  const { me } = useSession();
  const { node = '', vmid = '' } = useParams();
  const { data } = useOverview();
  if (!data) return <Loading />;
  const guest = data.guests.find((g) => g.node === node && g.kind === 'lxc' && g.vmid === Number(vmid));
  if (!guest) return <Removed />;
  return (
    <>
      <header className="page-head">
        <div>
          <div className="title-line">
            <h1>{guest.name}</h1>
            <Badge on={guest.running}>{t(guest.running ? 'guest.running' : 'guest.stopped')}</Badge>
          </div>
          <p className="muted">{t('guest.lxc', { vmid: guest.vmid, node })}</p>
        </div>
      </header>
      <GuestTabs guest={guest} />
      {!me.capabilities.admin ? (
        <p className="notice">{t('server.admin_only')}</p>
      ) : guest.running ? (
        children(guest)
      ) : (
        <p className="notice">{t('guest.start_first')}</p>
      )}
    </>
  );
}
