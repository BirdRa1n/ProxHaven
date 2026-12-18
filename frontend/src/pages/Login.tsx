import { type FormEvent, useCallback, useEffect, useState } from 'react';
import { api } from '../api/client';
import type { Realm } from '../api/types';
import { setLanguage, useT } from '../i18n';
import { Button, LanguagePicker, Logo, Problem } from '../ui';

const LAST_REALM = 'proxhaven.realm';

export function Login({ expired, onDone }: { expired: boolean; onDone: () => Promise<void> }) {
  const t = useT();
  const [realms, setRealms] = useState<Realm[]>([]);
  const [realm, setRealm] = useState('');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [code, setCode] = useState('');
  const [step, setStep] = useState<'password' | 'totp'>('password');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const loadRealms = useCallback(() => {
    setError(null);
    api.realms().then((list) => {
      setRealms(list);
      const last = localStorage.getItem(LAST_REALM);
      setRealm((list.find((r) => r.id === last) ?? list.find((r) => r.default) ?? list[0])?.id ?? '');
    }, setError);
  }, []);
  useEffect(loadRealms, [loadRealms]);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const reply = step === 'totp' ? await api.totp(code) : await api.login(username.trim(), realm, password);
      setPassword('');
      if (reply.totp) {
        setStep('totp');
      } else {
        localStorage.setItem(LAST_REALM, realm);
        await onDone();
      }
    } catch (problem) {
      setError(problem);
    } finally {
      setBusy(false);
    }
  }

  return (
    <main className="login">
      <form className="card" onSubmit={submit}>
        <Logo />
        <h1>{t(step === 'totp' ? 'login.totp_title' : 'login.title')}</h1>
        <p className="muted">{t(step === 'totp' ? 'login.totp_hint' : 'login.hint')}</p>
        {expired && !error && <p className="notice">{t('login.expired')}</p>}
        {error != null && <Problem error={error} onRetry={realms.length === 0 ? loadRealms : undefined} />}
        {step === 'password' ? (
          <>
            <label>
              {t('login.user')}
              <input value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="username" autoCapitalize="none" spellCheck={false} required autoFocus />
            </label>
            <label>
              {t('login.password')}
              <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" required />
            </label>
            <label>
              {t('login.realm')}
              <select value={realm} onChange={(e) => setRealm(e.target.value)} required>
                {realms.map((r) => (
                  <option key={r.id} value={r.id}>
                    {r.comment ?? r.id}
                  </option>
                ))}
              </select>
            </label>
          </>
        ) : (
          <label>
            {t('login.code')}
            <input value={code} onChange={(e) => setCode(e.target.value)} inputMode="numeric" autoComplete="one-time-code" required autoFocus />
          </label>
        )}
        <Button type="submit" variant="primary" disabled={busy}>
          {t(step === 'totp' ? 'login.verify' : 'login.submit')}
        </Button>
        {step === 'totp' && (
          <Button
            onClick={() => {
              setStep('password');
              setCode('');
              setError(null);
            }}
          >
            {t('login.back')}
          </Button>
        )}
        <LanguagePicker onChange={setLanguage} />
      </form>
    </main>
  );
}
