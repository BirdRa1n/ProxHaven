import { useEffect, useState } from 'react';
import { api } from './client';
import type { GuestKind, Sample } from './types';

const REFRESH_MS = 5 * 60 * 1000;

export interface History {
  samples: Sample[] | null;
  error: unknown;
}

const EMPTY: History = { samples: null, error: null };

/** Últimas 24 horas, relidas a cada 5 minutos. Uma falha mantém o que já está na tela. */
function useHistory(load: () => Promise<Sample[]> | null, key: string): History {
  const [state, setState] = useState<History & { key: string }>({ ...EMPTY, key });
  useEffect(() => {
    let current = true;
    const refresh = () =>
      load()?.then(
        (samples) => current && setState({ samples, error: null, key }),
        (error: unknown) =>
          current && setState((s) => ({ samples: s.key === key ? s.samples : null, error, key })),
      );
    void refresh();
    const timer = setInterval(refresh, REFRESH_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
    // `key` identifica tudo o que `load` usa.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  return state.key === key ? state : EMPTY;
}

export const useNodeHistory = (node: string | null) =>
  useHistory(() => (node ? api.nodeHistory(node) : null), node ?? '');

export const useGuestHistory = (node: string, kind: GuestKind, vmid: number) =>
  useHistory(() => api.guestHistory({ node, kind, vmid }), `${node}/${kind}/${vmid}`);
