import { type ButtonHTMLAttributes, type CSSProperties, type ReactNode, useId, useLayoutEffect, useRef } from 'react';
import i18next from 'i18next';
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

export type Tone = 'on' | 'off' | 'warn' | 'bad';

export function Status({ tone, children }: { tone: Tone; children: ReactNode }) {
  return <span className={`badge ${tone}`}>{children}</span>;
}

export function Badge({ on, children }: { on: boolean; children: ReactNode }) {
  return <Status tone={on ? 'on' : 'off'}>{children}</Status>;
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

/** Janela sobre a tela. `locked` impede que ela feche antes da hora. */
export function Dialog({ title, role, describedBy, locked, onCancel, children }: { title: string; role?: 'alertdialog'; describedBy?: string; locked?: boolean; onCancel: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  // Precisa fechar antes de sair da tela, para o foco voltar ao botão que abriu.
  useLayoutEffect(() => {
    const dialog = ref.current;
    if (dialog && !dialog.open) dialog.showModal();
    return () => dialog?.close();
  }, []);
  return (
    <dialog
      ref={ref}
      role={role}
      aria-labelledby={titleId}
      aria-describedby={describedBy}
      onCancel={(event) => {
        if (locked) event.preventDefault();
        else onCancel();
      }}
      // O navegador fecha à força no segundo Esc seguido.
      onClose={() => !ref.current?.open && onCancel()}
    >
      <h2 id={titleId}>{title}</h2>
      {children}
    </dialog>
  );
}

interface ConfirmProps {
  title: string;
  text: string;
  action: string;
  danger?: boolean;
  busy?: boolean;
  /** Falta alguma coisa para poder confirmar. */
  blocked?: boolean;
  children?: ReactNode;
  onConfirm: () => void;
  onCancel: () => void;
}

export function Confirm({ title, text, action, danger, busy, blocked, children, onConfirm, onCancel }: ConfirmProps) {
  const t = useT();
  const textId = useId();
  return (
    <Dialog title={title} role="alertdialog" describedBy={textId} locked={busy} onCancel={onCancel}>
      <p id={textId}>{text}</p>
      {children}
      <div className="dialog-actions">
        <Button onClick={onCancel} disabled={busy} autoFocus>
          {t('app.cancel')}
        </Button>
        <Button variant={danger ? 'danger' : 'primary'} disabled={busy || blocked} onClick={onConfirm}>
          {action}
        </Button>
      </div>
    </Dialog>
  );
}

/** Rótulo, campo e explicação, ligados para o leitor de tela. */
export function Field({ label, hint, children }: { label: string; hint?: string; children: (props: { id: string; 'aria-describedby'?: string }) => ReactNode }) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      {children({ id, 'aria-describedby': hint && `${id}-hint` })}
      {hint && (
        <p id={`${id}-hint`} className="hint">
          {hint}
        </p>
      )}
    </div>
  );
}

/**
 * Texto que explica o detalhe de uma recusa. Um detalhe conhecido, como `running`, tem texto próprio
 * em `errors.reason`; senão, `errors.detail` mostra o detalhe dentro de uma frase.
 */
function detailKey(code: string, detail: string): string | null {
  const reason = `errors.reason.${code}.${detail}`;
  if (/^[a-z_]+$/.test(detail) && i18next.exists(reason)) return reason;
  return i18next.exists(`errors.detail.${code}`) ? `errors.detail.${code}` : null;
}

/** Mensagem traduzida pelo código, com o texto original do Proxmox nos detalhes. */
export function Problem({ error, title, onRetry }: { error: unknown; title?: string; onRetry?: () => void }) {
  const t = useT();
  const { code, detail } = error instanceof ApiError ? error : new ApiError('internal', String(error));
  return (
    <div role="alert" className="notice bad">
      {title && <div className="strong">{title}</div>}
      <div>{t(`errors.${code}`, { defaultValue: t('errors.internal') })}</div>
      {detail &&
        (detailKey(code, detail) ? (
          <div className="strong">{t(detailKey(code, detail)!, { detail })}</div>
        ) : (
          <details>
            <summary>{t('app.details')}</summary>
            <code>{detail}</code>
          </details>
        ))}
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
