import { type ButtonHTMLAttributes, type CSSProperties, type ReactNode, useId, useLayoutEffect, useRef } from 'react';
import i18next from 'i18next';
import { ApiError } from '../api/client';
import { currentLanguage, type Language, LANGUAGES, useT } from '../i18n';

export function Logo({ size = 34 }: { size?: number }) {
  return <img src="/favicon.svg" alt="" width={size} height={size} />;
}

/** Ícones de traço, desenhados num quadro de 24 × 24. */
export const ICONS = {
  home: 'M4 13h6V4H4zM14 20h6v-9h-6zM4 20h6v-3H4zM14 4v3h6V4z',
  machines: 'M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01',
  network: 'M12 3v6M5 21v-5h14v5M12 9v7M9 3h6v6H9zM3 21h4M17 21h4',
  cpu: 'M9 3v2M15 3v2M9 19v2M15 19v2M3 9h2M3 15h2M19 9h2M19 15h2M6 6h12v12H6zM10 10h4v4h-4z',
  memory: 'M3 8h18v8H3zM7 8v8M11 8v8M15 8v8M6 16v3M18 16v3',
  traffic: 'M4 17 9 12l4 4 7-8M15 8h5v5',
  clock: 'M12 7v5l3 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z',
  bars: 'M4 20V10M10 20V4M16 20v-7M22 20H2',
  terminal: 'M4 5h16v14H4zM8 10l3 2-3 2M13 15h3',
  globe: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18',
  warning: 'M12 4 3 20h18zM12 10v4M12 17h.01',
  check: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM8 12l3 3 5-6',
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4',
  bell: 'M6 16V11a6 6 0 0 1 12 0v5l2 2H4zM10 21h4',
  logout: 'M15 4h4v16h-4M10 8l-4 4 4 4M6 12h10',
  panel: 'M4 5h16v14H4zM9.5 5v14',
  chevron: 'M7 10l5 5 5-5',
  lines: 'M4 18l5-6 4 3 7-9M4 20h16',
  areas: 'M4 20V14l5-5 4 3 7-6v14z',
  lock: 'M6 11h12v9H6zM9 11V8a3 3 0 0 1 6 0v3',
  console: 'M4 5h16v14H4zM8 10l3 2-3 2',
  power: 'M12 3v9M6.5 6.5a7.5 7.5 0 1 0 11 0',
  arrow: 'M5 12h14M13 6l6 6-6 6',
  server: 'M5 4h14v7H5zM5 13h14v7H5zM8 7.5h.01M8 16.5h.01',
  shield: 'M12 3 5 6v6c0 4.5 3 7.5 7 9 4-1.5 7-4.5 7-9V6zM9 12l2 2 4-4',
  folder: 'M3 6h6l2 2h10v11H3z',
  file: 'M6 3h8l4 4v14H6zM14 3v4h4',
  upload: 'M12 16V5M7 10l5-5 5 5M4 20h16',
  download: 'M12 4v11M7 10l5 5 5-5M4 20h16',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5',
  dots: 'M5 12h.01M12 12h.01M19 12h.01',
  box: 'M12 3 4 7v10l8 4 8-4V7zM4 7l8 4 8-4M12 11v10',
  key: 'M14 4a6 6 0 1 1-4.9 9.5L4 18.6V21h3v-2h2v-2h2l1.2-1.2A6 6 0 0 1 14 4zM16 8h.01',
} as const;

export type IconName = keyof typeof ICONS;

export function Icon({ name, className }: { name: IconName; className?: string }) {
  return (
    <svg viewBox="0 0 24 24" className={`icon ${className ?? ''}`} aria-hidden="true">
      <path d={ICONS[name]} />
    </svg>
  );
}

export function Card({ title, icon, aside, children, className = '', id }: { title: string; icon?: IconName; aside?: ReactNode; children: ReactNode; className?: string; id?: string }) {
  const titleId = useId();
  return (
    <section className={`card ${className}`} aria-labelledby={titleId} id={id}>
      <div className="card-head">
        <h2 id={titleId}>
          {icon && (
            <span className="icon-box" aria-hidden="true">
              <Icon name={icon} />
            </span>
          )}
          {title}
        </h2>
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
export function Dialog({ title, role, className, describedBy, locked, onCancel, children }: { title: string; role?: 'alertdialog'; className?: string; describedBy?: string; locked?: boolean; onCancel: () => void; children: ReactNode }) {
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
      className={className}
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

/** Cada idioma escrito nele mesmo. */
const NAMES: Record<Language, string> = { 'pt-BR': 'Português', en: 'English', es: 'Español' };

/** Seletor nativo: no celular abre a lista do próprio sistema. */
export function LanguagePicker({ onChange }: { onChange: (language: Language) => void }) {
  const t = useT();
  return (
    <label className="language">
      <span className="sr-only">{t('nav.language')}</span>
      <Icon name="globe" />
      <select value={currentLanguage()} onChange={(e) => onChange(e.target.value as Language)}>
        {LANGUAGES.map((language) => (
          <option key={language} value={language} lang={language}>
            {NAMES[language]}
          </option>
        ))}
      </select>
      <Icon name="chevron" className="chevron" />
    </label>
  );
}

/** Grupo de botões em que só um fica marcado, como o período de um gráfico. */
export function Segmented<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: { value: T; label: string; icon?: IconName }[]; onChange: (value: T) => void }) {
  return (
    <div className="segmented" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={o.value} type="button" aria-pressed={o.value === value} aria-label={o.icon ? o.label : undefined} title={o.icon ? o.label : undefined} onClick={() => onChange(o.value)}>
          {o.icon ? <Icon name={o.icon} /> : o.label}
        </button>
      ))}
    </div>
  );
}
