import { useEffect, useId, useRef, useState } from 'react';
import { Link } from 'react-router';
import type { Alert } from '../api/types';
import { useT } from '../i18n';
import { alertKey, useAlertText } from '../pages/alerts';
import { Icon } from '../ui';

/** Sino com os avisos do momento. Abre um painel com o atalho para cada um. */
export function AlertsMenu({ alerts }: { alerts: Alert[] }) {
  const t = useT();
  const text = useAlertText();
  const [open, setOpen] = useState(false);
  const panelId = useId();
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);

  // Fecha com um clique fora ou com Esc, devolvendo o foco ao sino.
  useEffect(() => {
    if (!open) return;
    const onPointer = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setOpen(false);
        button.current?.focus();
      }
    };
    document.addEventListener('pointerdown', onPointer);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('pointerdown', onPointer);
      document.removeEventListener('keydown', onKey);
    };
  }, [open]);

  const count = alerts.length;
  return (
    <div className="popover-root" ref={root}>
      <button
        ref={button}
        type="button"
        className="icon-button"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={count ? t('nav.alerts_count', { count }) : t('nav.alerts_none')}
        title={t('nav.alerts')}
        onClick={() => setOpen((o) => !o)}
      >
        <Icon name="bell" />
        {count > 0 && (
          <span className="bell-count" aria-hidden="true">
            {count > 9 ? '9+' : count}
          </span>
        )}
      </button>
      {open && (
        <div id={panelId} className="popover">
          <p className="popover-title">
            <Icon name="warning" />
            {count ? t('home.attention', { count }) : t('nav.alerts')}
          </p>
          {count === 0 ? (
            <p className="popover-empty">
              <Icon name="check" />
              {t('home.no_alerts')}
            </p>
          ) : (
            <ul>
              {alerts.map((a) => {
                const { title, hint, to } = text(a);
                const body = (
                  <>
                    <span className="strong">{title}</span>
                    {hint && <span className="muted">{hint}</span>}
                  </>
                );
                return (
                  <li key={alertKey(a)}>
                    {to ? (
                      <Link to={to} onClick={() => setOpen(false)}>
                        {body}
                      </Link>
                    ) : (
                      <div>{body}</div>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}
