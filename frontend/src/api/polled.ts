import { useCallback, useEffect, useRef, useState } from 'react';
import type { Options } from './client';

/**
 * Lê ao abrir e, com `every`, de tempos em tempos enquanto a aba está visível. Uma falha mantém os
 * dados anteriores. `load` precisa ser estável, com `useCallback`.
 */
export function usePolled<T>(load: (options: Options) => Promise<T>, every?: number) {
  const [state, setState] = useState<{ data: T | null; error: unknown }>({ data: null, error: null });
  const turn = useRef(0);

  const set = useCallback((data: T) => {
    turn.current += 1;
    setState({ data, error: null });
  }, []);

  const reload = useCallback(
    async (background = false) => {
      const mine = (turn.current += 1);
      try {
        const data = await load({ background });
        if (turn.current === mine) setState({ data, error: null });
      } catch (error) {
        if (turn.current === mine) setState((s) => ({ ...s, error }));
      }
    },
    [load],
  );

  useEffect(() => {
    void reload();
    const timer = every && setInterval(() => document.visibilityState === 'visible' && void reload(true), every);
    return () => {
      turn.current += 1;
      if (timer) clearInterval(timer);
    };
  }, [reload, every]);

  return { ...state, reload, set };
}

/** Uma ação por vez, com o andamento e a recusa dela. */
export function useAction() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  /** Devolve `true` quando deu certo. */
  const run = useCallback(async (action: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
      return true;
    } catch (problem) {
      setError(problem);
      return false;
    } finally {
      setBusy(false);
    }
  }, []);
  return { busy, error, run };
}
