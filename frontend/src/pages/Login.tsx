import { type FormEvent, useCallback, useEffect, useState } from 'react';
import { api } from '../api/client';
import type { Realm } from '../api/types';
import { setLanguage, useT } from '../i18n';
import { Button, Icon, LanguagePicker, Logo, Problem } from '../ui';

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
      <section className="login-panel">
        <div className="login-top">
          <span className="brand">
            <Logo size={30} />
            <span>ProxHaven</span>
          </span>
          <LanguagePicker onChange={setLanguage} />
        </div>
        <form className="login-form" onSubmit={submit}>
          <div className="login-head">
            <span className="login-badge" aria-hidden="true">
              <Icon name={step === 'totp' ? 'key' : 'lock'} />
            </span>
            <h1>{t(step === 'totp' ? 'login.totp_title' : 'login.title')}</h1>
            <p className="muted">{t(step === 'totp' ? 'login.totp_hint' : 'login.hint')}</p>
          </div>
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
          <Button type="submit" variant="primary" className="solid" disabled={busy}>
            {t(step === 'totp' ? 'login.verify' : 'login.submit')}
            <Icon name="arrow" />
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
          <p className="login-secure">
            <Icon name="shield" />
            {t('login.secure')}
          </p>
        </form>
        <p className="login-foot">{t('login.disclaimer')}</p>
      </section>
      <Showcase />
    </main>
  );
}

const FEATURES = [
  ['traffic', 'login.feature_live'],
  ['console', 'login.feature_console'],
  ['network', 'login.feature_network'],
] as const;

/** Lado decorativo: o que o painel faz, com um esboço animado do painel por trás. */
function Showcase() {
  const t = useT();
  return (
    <aside className="login-art">
      <div className="art-glow" aria-hidden="true" />
      <div className="art-grid" aria-hidden="true" />
      <div className="art-copy">
        <p className="eyebrow">{'Proxmox VE · ProxHaven'}</p>
        <p className="art-title">{t('login.tagline')}</p>
        <ul>
          {FEATURES.map(([icon, key]) => (
            <li key={key}>
              <span className="icon-box">
                <Icon name={icon} />
              </span>
              {t(key)}
            </li>
          ))}
        </ul>
      </div>
      <div className="art-window" aria-hidden="true">
        <div className="art-bar">
          <i />
          <i />
          <i />
        </div>
        <div className="art-body">
          <div className="art-kpis">
            <b />
            <b />
            <b />
          </div>
          <svg viewBox="0 0 400 120" preserveAspectRatio="none">
            <path className="art-line a" d="M0 90 C40 70 70 95 110 72 S180 30 220 55 S300 95 340 48 S380 30 400 36" />
            <path className="art-line b" d="M0 105 C50 100 80 88 120 96 S200 70 240 82 S320 64 360 76 S390 70 400 72" />
          </svg>
          <div className="art-term">
            <span />
            <span />
            <span />
            <span className="caret" />
          </div>
        </div>
      </div>
    </aside>
  );
}
