import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError, api } from './client';
import type { NetOp, NetReply, NetworkView } from './network-types';

const REFRESH_MS = 10_000;

export interface Network {
  view: NetworkView | null;
  /** Falha da última leitura. A visão anterior continua na tela. */
  error: unknown;
  /** Horário da última leitura que deu certo, em milissegundos. */
  readAt: number;
  reload: () => Promise<void>;
  change: (op: NetOp) => Promise<NetReply>;
}

/** Área de rede, relida a cada 10 segundos com a aba visível. As mudanças partem da revisão na tela. */
export function useNetwork(): Network {
  const [state, setState] = useState<{ view: NetworkView | null; error: unknown; readAt: number }>({ view: null, error: null, readAt: 0 });
  const revision = useRef<number | null>(null);
  // Cada leitura ou mudança descarta as leituras que começaram antes dela.
  const turn = useRef(0);
  const pending = useRef(0);
  const queue = useRef<Promise<unknown>>(Promise.resolve());

  const accept = useCallback((view: NetworkView) => {
    turn.current += 1;
    revision.current = view.revision;
    setState({ view, error: null, readAt: Date.now() });
  }, []);

  const read = useCallback(
    async (background: boolean) => {
      const mine = (turn.current += 1);
      pending.current += 1;
      try {
        const view = await api.network({ background });
        if (turn.current === mine) accept(view);
      } catch (error) {
        if (turn.current === mine) setState((s) => ({ ...s, error }));
      } finally {
        pending.current -= 1;
      }
    },
    [accept],
  );

  const change = useCallback(
    (op: NetOp) => {
      const run = async () => {
        turn.current += 1;
        pending.current += 1;
        try {
          const reply = await api.changeNetwork({ revision: revision.current, op });
          if (reply.reply !== 'task') accept(reply.view);
          return reply;
        } catch (error) {
          // O resultado pode ter ficado pela metade: a tela volta a mostrar o que existe de fato.
          const fresh = read(true);
          if (error instanceof ApiError && error.code === 'network.stale') await fresh;
          throw error;
        } finally {
          pending.current -= 1;
        }
      };
      // Uma de cada vez, para a seguinte já levar a revisão nova.
      const result = queue.current.then(run);
      queue.current = result.catch(() => {});
      return result;
    },
    [accept, read],
  );

  useEffect(() => {
    void read(false);
    const refresh = () => {
      if (document.visibilityState === 'visible' && pending.current === 0) void read(true);
    };
    const timer = setInterval(refresh, REFRESH_MS);
    document.addEventListener('visibilitychange', refresh);
    return () => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', refresh);
    };
  }, [read]);

  const reload = useCallback(() => read(false), [read]);
  return { ...state, reload, change };
}
