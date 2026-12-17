import { type ButtonHTMLAttributes, type CSSProperties, type ReactNode, useId, useLayoutEffect, useRef } from 'react';
import { ApiError } from '../api/client';
import { currentLanguage, type Language, LANGUAGES, useT } from '../i18n';

export function Logo() {
  return <img src="/favicon.svg" alt="" width={34} height={34} />;
}

export function Card({ title, aside, children, className = '' }: { title: string; aside?: ReactNode; children: ReactNode; className?: string }) {
  const id = useId();
  return (
    <section className={`card ${className}`} aria-labelledby={id}>
      <div className="card-head">
        <h2 id={id}>{title}</h2>
        {aside}
      </div>
      {children}
    </section>
  );
}

type Variant = 'primary' | 'secondary' | 'danger';

export function Button({ variant = 'secondary', className = '', ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant }) {
  return <button type="button" {...props} className={`button ${variant} ${className}`} />;
}

export function Badge({ on, children }: { on: boolean; children: ReactNode }) {
  return <span className={`badge ${on ? 'on' : 'off'}`}>{children}</span>;
}

const RADIUS = 34;
const LENGTH = 2 * Math.PI * RADIUS;

/** Uso em forma de anel. `value` é uma fração, ou `null` quando não se sabe. */
export function Ring({ label, value, text, hint, color }: { label: string; value: number | null; text: string; hint: string; color: string }) {
  const filled = Math.min(1, Math.max(0, value ?? 0)) * LENGTH;
  return (
    <div className="ring">
      <svg viewBox="0 0 80 80" aria-hidden="true">
        <circle cx="40" cy="40" r={RADIUS} className="ring-track" />
        {filled > 0 && (
          <circle cx="40" cy="40" r={RADIUS} stroke={color} strokeDasharray={`${filled} ${LENGTH}`} className="ring-fill" />
        )}
        <text x="40" y="41" className="ring-text">
          {text}
        </text>
      </svg>
      <div>
        <div className="strong">{label}</div>
        <div className="sr-only">{text}</div>
        <div className="muted">{hint}</div>
      </div>
    </div>
  );
}

export function Meter({ value, color }: { value: number; color: string }) {
  return (
    <div className="meter" aria-hidden="true">
      <div style={{ width: `${Math.min(100, value * 100)}%`, background: color } as CSSProperties} />
    </div>
  );
}

export function Confirm({ title, text, action, danger, onConfirm, onCancel }: { title: string; text: string; action: string; danger?: boolean; onConfirm: () => void; onCancel: () => void }) {
  const t = useT();
  const ref = useRef<HTMLDialogElement>(null);
  const [titleId, textId] = [useId(), useId()];
  // Precisa fechar antes de sair da tela, para o foco voltar ao botão que abriu.
  useLayoutEffect(() => {
    const dialog = ref.current;
    if (dialog && !dialog.open) dialog.showModal();
    return () => dialog?.close();
  }, []);
  return (
    <dialog ref={ref} role="alertdialog" aria-labelledby={titleId} aria-describedby={textId} onCancel={onCancel}>
      <h2 id={titleId}>{title}</h2>
      <p id={textId}>{text}</p>
      <div className="dialog-actions">
        <Button onClick={onCancel} autoFocus>
          {t('app.cancel')}
        </Button>
        <Button variant={danger ? 'danger' : 'primary'} onClick={onConfirm}>
          {action}
        </Button>
      </div>
    </dialog>
  );
}

/** Mensagem traduzida pelo código, com o texto original do Proxmox nos detalhes. */
export function Problem({ error, title, onRetry }: { error: unknown; title?: string; onRetry?: () => void }) {
  const t = useT();
  const { code, detail } = error instanceof ApiError ? error : new ApiError('internal', String(error));
  return (
    <div role="alert" className="notice bad">
      {title && <div className="strong">{title}</div>}
      <div>{t(`errors.${code}`, { defaultValue: t('errors.internal') })}</div>
      {detail && (
        <details>
          <summary>{t('app.details')}</summary>
          <code>{detail}</code>
        </details>
      )}
      {onRetry && <Button onClick={onRetry}>{t('app.retry')}</Button>}
    </div>
  );
}

export function Loading() {
  const t = useT();
  return (
    <p className="muted" role="status">
      {t('app.loading')}
    </p>
  );
}

const NAMES: Record<Language, [string, string]> = {
  'pt-BR': ['PT', 'Português (Brasil)'],
  en: ['EN', 'English'],
  es: ['ES', 'Español'],
};

export function LanguagePicker({ onChange }: { onChange: (language: Language) => void }) {
  const t = useT();
  return (
    <div className="languages" role="group" aria-label={t('nav.language')}>
      {LANGUAGES.map((language) => (
        <button
          key={language}
          type="button"
          lang={language}
          aria-pressed={currentLanguage() === language}
          onClick={() => onChange(language)}
        >
          {NAMES[language][0]}
          <span className="sr-only">{NAMES[language][1]}</span>
        </button>
      ))}
    </div>
  );
}
