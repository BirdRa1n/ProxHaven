import { useEffect, useRef, useState } from 'react';
import { serverNow } from '../../api/client';
import type { PlaceView } from '../../api/network-types';
import { useT } from '../../i18n';
import { Button, Problem } from '../../ui';
import type { LoadedNetwork } from './NetworkArea';
import { useRun, Working } from './parts';
import { PortChecks } from './PortChecks';

/** Instantes em que o leitor de tela avisa, em segundos. */
const MARKS = [10, 30, 60];
const RECHECK_MS = 3000;

/** Segundos que faltam, pelo relógio do servidor. */
function useRemaining(until: number) {
  const left = () => Math.max(0, Math.ceil(until - serverNow() / 1000));
  const [, tick] = useState(0);
  useEffect(() => {
    const timer = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(timer);
  }, []);
  return left();
}

const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;

/** Máquina assumida à espera de confirmação. Sem ela, a própria máquina volta atrás. */
export function Countdown({ net, place, until }: { net: LoadedNetwork; place: PlaceView; until: number }) {
  const t = useT();
  const heading = useRef<HTMLHeadingElement>(null);
  const remaining = useRemaining(until);
  const { busy, error, run } = useRun(net);
  const { reload } = net;
  const over = remaining === 0;

  // O botão que começou o teste sumiu; o foco vai para o que precisa de resposta.
  useEffect(() => heading.current?.focus(), []);

  const last = useRef(remaining);
  const [mark, setMark] = useState<number | null>(null);
  useEffect(() => {
    const crossed = MARKS.find((m) => last.current > m && remaining <= m);
    last.current = remaining;
    if (crossed) setMark(crossed);
  }, [remaining]);

  useEffect(() => {
    if (!over) return;
    void reload(true);
    const timer = setInterval(() => void reload(true), RECHECK_MS);
    return () => clearInterval(timer);
  }, [over, reload]);

  const { name } = place;
  return (
    <div className="stack">
      <h3 ref={heading} tabIndex={-1}>
        {t('net.switch.trying', { name })}
      </h3>
      <p className="sr-only" aria-live="assertive" data-countdown="">
        {mark !== null && !over && t('net.switch.announce', { seconds: mark })}
      </p>
      {over ? (
        <p className="notice warn" role="status">
          {t('net.switch.time_over', { name })}
        </p>
      ) : (
        <>
          <div>
            <div className="muted">{t('net.switch.time_left')}</div>
            <div className="big" role="timer">
              {clock(remaining)}
            </div>
          </div>
          <p>{t('net.switch.trying_text')}</p>
          <div className="actions">
            <Button variant="primary" disabled={busy} onClick={() => void run({ op: 'keep', place: place.place })}>
              {t('net.switch.keep')}
            </Button>
            <Button disabled={busy} onClick={() => void run({ op: 'give_back', place: place.place })}>
              {t('net.switch.give_back')}
            </Button>
          </div>
        </>
      )}
      {busy && <Working />}
      {error != null && <Problem error={error} />}
      <PortChecks net={net} checks={place.checks} />
    </div>
  );
}
