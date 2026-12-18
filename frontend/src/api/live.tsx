import { createContext, type ReactNode, useContext, useEffect, useState } from 'react';
import { api } from './client';
import type { Overview } from './types';

interface Live {
  data: Overview | null;
  /** Horário dos dados na tela, quando pararam de chegar. */
  staleSince: number | null;
}

const LiveContext = createContext<Live>({ data: null, staleSince: null });
const RECONNECT_MS = 5000;

export const useOverview = () => useContext(LiveContext);

/** Mantém o canal ao vivo aberto enquanto o painel estiver na tela. */
export function LiveProvider({ onExpired, children }: { onExpired: () => void; children: ReactNode }) {
  const [live, setLive] = useState<Live>({ data: null, staleSince: null });

  useEffect(() => {
    let source: EventSource;
    let timer: ReturnType<typeof setTimeout>;
    const stale = (since?: number) =>
      setLive((l) => ({ ...l, staleSince: l.staleSince ?? since ?? l.data?.at ?? Date.now() }));
    const connect = () => {
      source = new EventSource('/api/live');
      source.addEventListener('overview', (event) => {
        setLive({ data: JSON.parse((event as MessageEvent<string>).data), staleSince: null });
      });
      source.addEventListener('stale', (event) => stale(JSON.parse((event as MessageEvent<string>).data).since));
      source.addEventListener('expired', () => {
        source.close();
        onExpired();
      });
      source.addEventListener('error', () => {
        stale();
        // Fechado de vez: ou a sessão acabou (`me` avisa) ou o painel está reiniciando.
        if (source.readyState === EventSource.CLOSED) {
          timer = setTimeout(() => void api.me().then(connect, retry), RECONNECT_MS);
        }
      });
    };
    const retry = (error: { code?: string }) => {
      if (error.code !== 'auth.expired') timer = setTimeout(() => void api.me().then(connect, retry), RECONNECT_MS);
    };
    connect();
    return () => {
      clearTimeout(timer);
      source.close();
    };
  }, [onExpired]);

  return <LiveContext.Provider value={live}>{children}</LiveContext.Provider>;
}
