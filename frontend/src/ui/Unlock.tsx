import { type FormEvent, useEffect, useState } from 'react';
import { ApiError, api, handleLocked } from '../api/client';
import { useAction } from '../api/polled';
import { useSession } from '../api/session';
import { isCode } from '../api/tools';
import { useT } from '../i18n';
import { Button, Dialog, Field, Problem } from './index';

interface Waiting {
  done: () => void;
  cancel: () => void;
}

/**
 * Pede senha e código quando uma área sensível está bloqueada. Quem fez o pedido espera e continua
 * de onde parou; vários pedidos ao mesmo tempo esperam a mesma janela.
 */
export function Unlock() {
  const [waiting, setWaiting] = useState<Waiting | null>(null);
  useEffect(() => {
    let shared: Promise<void> | null = null;
    handleLocked(() => {
      shared ??= new Promise<void>((resolve, reject) =>
        setWaiting({ done: resolve, cancel: () => reject(new ApiError('auth.locked')) }),
      ).finally(() => {
        shared = null;
        setWaiting(null);
      });
      return shared;
    });
    return () => handleLocked(null);
  }, []);
  return waiting && <UnlockDialog {...waiting} />;
}

const STEPS = ['open', 'add', 'recovery', 'back'] as const;

function UnlockDialog({ done, cancel }: Waiting) {
  const t = useT();
  const { me } = useSession();
  const { busy, error, run } = useAction();
  const [password, setPassword] = useState('');
  const [code, setCode] = useState('');
  const missing = isCode(error, 'auth.tfa_required');

  async function submit(event: FormEvent) {
    event.preventDefault();
    const ok = await run(() => api.unlock(password, code.trim()));
    if (ok) done();
    else setCode('');
  }

  return (
    <Dialog title={t('lock.title')} locked={busy} onCancel={cancel}>
      {missing ? (
        <>
          <p>{t('lock.missing', { user: me.userid })}</p>
          <ol className="bullets numbered">
            {STEPS.map((step) => (
              <li key={step}>{t(`lock.step.${step}`, { user: me.userid })}</li>
            ))}
          </ol>
          <div className="dialog-actions">
            <Button onClick={cancel}>{t('app.close')}</Button>
          </div>
        </>
      ) : (
        <>
          <p>{t('lock.hint')}</p>
          <form onSubmit={(e) => void submit(e)}>
            {/* Para o gerenciador de senhas saber de qual conta é. */}
            <input className="sr-only" tabIndex={-1} aria-hidden="true" readOnly value={me.userid} autoComplete="username" />
            <Field label={t('lock.password', { user: me.userid })}>
              {(props) => (
                <input {...props} type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" required autoFocus />
              )}
            </Field>
            <Field label={t('login.code')} hint={t('lock.code_hint')}>
              {(props) => (
                <input {...props} value={code} onChange={(e) => setCode(e.target.value)} inputMode="numeric" autoComplete="one-time-code" required />
              )}
            </Field>
            {error != null && <Problem error={error} />}
            <div className="dialog-actions">
              <Button onClick={cancel} disabled={busy}>
                {t('app.cancel')}
              </Button>
              <Button type="submit" variant="primary" disabled={busy}>
                {t('lock.submit')}
              </Button>
            </div>
          </form>
        </>
      )}
    </Dialog>
  );
}
