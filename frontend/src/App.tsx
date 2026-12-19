import { useCallback, useEffect, useMemo, useState } from 'react';
import { BrowserRouter, Link, Navigate, Route, Routes } from 'react-router';
import { ApiError, api, handleExpired } from './api/client';
import { LiveProvider } from './api/live';
import { SessionContext } from './api/session';
import type { Me } from './api/types';
import { updating } from './api/updates';
import { type Language, setLanguage, useT } from './i18n';
import { Layout } from './Layout';
import { Account } from './pages/Account';
import { Console } from './pages/Console';
import { Docker } from './pages/Docker';
import { Guest } from './pages/Guest';
import { GuestArea } from './pages/GuestTabs';
import { Home } from './pages/Home';
import { Login } from './pages/Login';
import { Machines } from './pages/Machines';
import { Cloudflare } from './pages/network/Cloudflare';
import { NetworkArea } from './pages/network/NetworkArea';
import { Ports } from './pages/network/Ports';
import { Takeover } from './pages/network/Takeover';
import { Vps } from './pages/network/Vps';
import { VpsDetail } from './pages/network/VpsDetail';
import { ServerArea, ServerFiles, ServerTerminal, ServerUsage } from './pages/server/ServerArea';
import { HostNetwork } from './pages/server/HostNetwork';
import { FileManager } from './files/FileManager';
import { Loading, Problem } from './ui';
import { Unlock } from './ui/Unlock';

type Status = { kind: 'loading' } | { kind: 'login'; expired: boolean } | { kind: 'failed'; error: unknown } | { kind: 'ready'; me: Me };

export function App() {
  const [status, setStatus] = useState<Status>({ kind: 'loading' });

  const load = useCallback(async () => {
    try {
      const me = await api.me();
      if (me.language) setLanguage(me.language);
      setStatus({ kind: 'ready', me });
    } catch (error) {
      if (!(error instanceof ApiError && error.code === 'auth.expired')) setStatus({ kind: 'failed', error });
    }
  }, []);

  // O endereço não muda: depois de entrar, a pessoa volta para a mesma tela.
  const expire = useCallback(() => {
    if (updating.active) updating.reload();
    else setStatus((s) => (s.kind === 'login' ? s : { kind: 'login', expired: s.kind === 'ready' }));
  }, []);

  useEffect(() => {
    handleExpired(expire);
    void load();
  }, [expire, load]);

  const me = status.kind === 'ready' ? status.me : null;
  const session = useMemo(
    () =>
      me && {
        me,
        changeLanguage(language: Language) {
          setLanguage(language);
          api.savePrefs(language).catch(() => {});
        },
        logout() {
          const leave = () => setStatus({ kind: 'login', expired: false });
          api.logout().then(leave, leave);
        },
      },
    [me],
  );

  if (status.kind === 'loading') return <Loading />;
  if (status.kind === 'failed') return <Problem error={status.error} onRetry={() => void load()} />;
  if (status.kind === 'login') return <Login expired={status.expired} onDone={load} />;
  return (
    <SessionContext.Provider value={session}>
      <LiveProvider onExpired={expire}>
        <BrowserRouter>
          <Routes>
            <Route element={<Layout />}>
              <Route index element={<Home />} />
              <Route path="machines" element={<Machines />} />
              <Route path="machines/:node/:kind/:vmid" element={<Guest />} />
              <Route path="machines/:node/:kind/:vmid/console" element={<Console />} />
              <Route path="machines/:node/lxc/:vmid/files" element={<GuestArea>{(g) => <FileManager place={g.vmid} />}</GuestArea>} />
              <Route path="machines/:node/lxc/:vmid/docker" element={<GuestArea>{(g) => <Docker vmid={g.vmid} />}</GuestArea>} />
              <Route path="account" element={<Account />} />
              <Route path="server" element={<ServerArea />}>
                <Route index element={<Navigate to="/server/usage" replace />} />
                <Route path="usage" element={<ServerUsage />} />
                <Route path="terminal" element={<ServerTerminal />} />
                <Route path="files" element={<ServerFiles />} />
                <Route path="interfaces" element={<HostNetwork />} />
              </Route>
              <Route path="network" element={<NetworkArea />}>
                <Route index element={<Navigate to="/network/ports" replace />} />
                <Route path="ports" element={<Ports />} />
                <Route path="vps" element={<Vps />} />
                <Route path="vps/:id" element={<VpsDetail />} />
                <Route path="cloudflare" element={<Cloudflare />} />
                <Route path="takeover" element={<Takeover />} />
              </Route>
              <Route path="migration" element={<Navigate to="/network/takeover" replace />} />
              <Route path="*" element={<Missing />} />
            </Route>
          </Routes>
          <Unlock />
        </BrowserRouter>
      </LiveProvider>
    </SessionContext.Provider>
  );
}

function Missing() {
  const t = useT();
  return (
    <>
      <h1>{t('app.page_missing')}</h1>
      <Link to="/">{t('app.go_home')}</Link>
    </>
  );
}
