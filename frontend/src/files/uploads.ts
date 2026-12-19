import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiError } from '../api/client';
import { isCode, tools } from '../api/tools';
import type { Place } from '../api/tools-types';

/** Cabe com folga no limite do servidor e faz o andamento avançar também em conexão lenta. */
export const PART = 4 * 1024 * 1024;
const RETRY_MS = [1000, 3000, 10_000, 30_000];

export interface Upload {
  id: string;
  file: File;
  dir: string;
  sent: number;
  /** `exists`: já há um arquivo com este nome, e a pessoa decide. */
  state: 'waiting' | 'sending' | 'done' | 'exists' | 'failed' | 'canceled';
  error?: unknown;
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const newId = () => [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, '0')).join('');

/** Fila de envios, um por vez e em partes. Sair da tela cancela o que falta. */
export function useUploads(place: Place, onDone: (dir: string) => void) {
  const [uploads, setUploads] = useState<Upload[]>([]);
  const queue = useRef<Promise<void>>(Promise.resolve());
  const canceled = useRef(new Set<string>());
  const left = useRef(false);

  const patch = useCallback(
    (id: string, change: Partial<Upload>) => setUploads((all) => all.map((u) => (u.id === id ? { ...u, ...change } : u))),
    [],
  );

  const send = useCallback(
    async ({ id, file, dir }: Upload, replace: boolean) => {
      const stopped = () => left.current || canceled.current.has(id);
      if (stopped()) return;
      patch(id, { state: 'sending' });
      let offset = 0;
      let failures = 0;
      try {
        for (let done = false; !done; ) {
          const part = { dir, name: file.name, upload: id, offset, size: file.size, replace };
          try {
            const reply = await tools.upload(place, part, file.slice(offset, offset + PART));
            if (!reply.done && reply.received <= offset) throw new ApiError('internal');
            ({ received: offset, done } = reply);
            failures = 0;
            patch(id, { sent: offset });
          } catch (error) {
            // Uma parte repetida substitui o que tinha chegado dela.
            if (!isCode(error, 'offline') || failures >= RETRY_MS.length || stopped()) throw error;
            await wait(RETRY_MS[failures++]!);
          }
          if (!done && stopped()) {
            await tools.change(place, { op: 'cancel_upload', dir, upload: id }).catch(() => {});
            return;
          }
        }
        patch(id, { state: 'done', sent: file.size });
        onDone(dir);
      } catch (error) {
        patch(id, isCode(error, 'files.exists') ? { state: 'exists', sent: 0 } : { state: 'failed', error });
      }
    },
    [place, patch, onDone],
  );

  const enqueue = useCallback(
    (upload: Upload, replace: boolean) => {
      queue.current = queue.current.then(() => send(upload, replace));
    },
    [send],
  );

  const add = useCallback(
    (dir: string, files: File[]) => {
      const added = files.map((file): Upload => ({ id: newId(), file, dir, sent: 0, state: 'waiting' }));
      setUploads((all) => [...all, ...added]);
      for (const upload of added) enqueue(upload, false);
    },
    [enqueue],
  );

  /** Recomeça com outro número, para não misturar com o que já chegou. */
  const again = useCallback(
    (old: Upload, replace: boolean) => {
      const upload: Upload = { ...old, id: newId(), sent: 0, state: 'waiting', error: undefined };
      setUploads((all) => all.map((u) => (u.id === old.id ? upload : u)));
      enqueue(upload, replace);
    },
    [enqueue],
  );

  const cancel = useCallback(
    (id: string) => {
      canceled.current.add(id);
      patch(id, { state: 'canceled' });
    },
    [patch],
  );

  const active = uploads.some((u) => u.state === 'waiting' || u.state === 'sending');
  useEffect(() => {
    if (!active) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [active]);
  useEffect(() => {
    left.current = false;
    return () => {
      left.current = true;
    };
  }, []);

  return { uploads, active, add, again, cancel, clear: () => setUploads([]) };
}
