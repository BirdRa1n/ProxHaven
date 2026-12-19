import { type KeyboardEvent, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import { guestPath } from '../api/client';
import { useOverview } from '../api/live';
import { useSession } from '../api/session';
import { useT } from '../i18n';
import { kindLabel } from '../pages/guestKind';
import { Icon, type IconName } from '../ui';

interface Entry {
  id: string;
  group: 'pages' | 'machines';
  icon: IconName;
  label: string;
  detail: string;
  to: string;
  /** Texto em que a busca procura, já em minúsculas. */
  haystack: string;
  running?: boolean;
}

const normalize = (text: string) =>
  text
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase();

/** Busca de telas e máquinas, aberta por Ctrl K. Setas escolhem, Enter abre. */
export function Search({ onClose }: { onClose: () => void }) {
  const t = useT();
  const navigate = useNavigate();
  const { me } = useSession();
  const { data } = useOverview();
  const ref = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const listId = useId();
  const titleId = useId();
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);

  useLayoutEffect(() => {
    const dialog = ref.current;
    if (dialog && !dialog.open) dialog.showModal();
    input.current?.focus();
    return () => dialog?.close();
  }, []);

  const entries = useMemo<Entry[]>(() => {
    const page = (id: string, icon: IconName, label: string, to: string): Entry => ({ id, icon, label, to, group: 'pages', detail: to, haystack: normalize(label) });
    const network = (key: string) => `${t('nav.network')} · ${t(`net.${key}`)}`;
    const server = (key: string) => `${t('nav.server')} · ${t(`server.${key}`)}`;
    const pages: Entry[] = [
      page('home', 'home', t('nav.home'), '/'),
      page('machines', 'machines', t('nav.machines'), '/machines'),
      ...(me.capabilities.admin
        ? [
            page('ports', 'network', network('ports'), '/network/ports'),
            page('vps', 'server', network('vps'), '/network/vps'),
            page('cloudflare', 'globe', network('cloudflare'), '/network/cloudflare'),
            page('usage', 'bars', server('usage'), '/server/usage'),
          ]
        : []),
      ...(me.capabilities.root
        ? [
            page('terminal', 'terminal', server('terminal'), '/server/terminal'),
            page('files', 'folder', server('files'), '/server/files'),
            page('interfaces', 'network', server('interfaces'), '/server/interfaces'),
          ]
        : []),
      page('account', 'key', t('nav.account'), '/account'),
    ];
    const machines: Entry[] = (data?.guests ?? []).map((g) => {
      const detail = `${kindLabel(g.kind)} ${g.vmid} · ${g.node}`;
      return {
        id: guestPath(g),
        group: 'machines',
        icon: g.kind === 'qemu' ? 'console' : 'machines',
        label: g.name,
        detail,
        to: `/machines/${guestPath(g)}`,
        haystack: normalize(`${g.name} ${detail} ${g.vmid}`),
        running: g.running,
      };
    });
    return [...pages, ...machines];
  }, [t, me.capabilities.admin, me.capabilities.root, data?.guests]);

  const words = normalize(query).split(/\s+/).filter(Boolean);
  const found = entries.filter((e) => words.every((w) => e.haystack.includes(w)));
  const current = found[Math.min(active, found.length - 1)];

  function open(entry: Entry | undefined) {
    if (!entry) return;
    onClose();
    void navigate(entry.to);
  }

  function onKeyDown(event: KeyboardEvent<HTMLInputElement>) {
    const moves: Record<string, number> = { ArrowDown: 1, ArrowUp: -1 };
    if (event.key in moves) {
      event.preventDefault();
      const next = (found.indexOf(current!) + moves[event.key]! + found.length) % Math.max(1, found.length);
      setActive(next);
      document.getElementById(`${listId}-${next}`)?.scrollIntoView({ block: 'nearest' });
    } else if (event.key === 'Enter') {
      event.preventDefault();
      open(current);
    }
  }

  const groups = (['pages', 'machines'] as const).map((group) => ({ group, items: found.filter((e) => e.group === group) }));
  return (
    <dialog
      ref={ref}
      className="palette"
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClick={(event) => event.target === ref.current && onClose()}
    >
      <h2 id={titleId} className="sr-only">
        {t('search.label')}
      </h2>
      <div className="palette-input">
        <Icon name="search" />
        <input
          ref={input}
          role="combobox"
          aria-expanded="true"
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={current ? `${listId}-${found.indexOf(current)}` : undefined}
          aria-label={t('search.label')}
          placeholder={t('search.placeholder')}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            setActive(0);
          }}
          onKeyDown={onKeyDown}
          autoComplete="off"
          spellCheck={false}
        />
        <kbd aria-hidden="true">{'Esc'}</kbd>
      </div>
      <div id={listId} role="listbox" aria-label={t('search.label')} className="palette-list">
        {found.length === 0 && <p className="palette-empty">{t('search.empty', { query })}</p>}
        {groups.map(
          ({ group, items }) =>
            items.length > 0 && (
              <div key={group} role="group" aria-label={t(`search.${group}`)}>
                <p className="palette-group" aria-hidden="true">
                  {t(`search.${group}`)}
                </p>
                {items.map((entry) => {
                  const index = found.indexOf(entry);
                  return (
                    <div
                      key={entry.id}
                      id={`${listId}-${index}`}
                      role="option"
                      aria-selected={entry === current}
                      className="palette-option"
                      onPointerMove={() => setActive(index)}
                      onClick={() => open(entry)}
                    >
                      <span className="icon-box">
                        <Icon name={entry.icon} />
                      </span>
                      <span className="palette-text">
                        <span className="ellipsis">{entry.label}</span>
                        <span className="ellipsis muted">{entry.detail}</span>
                      </span>
                      {entry.running != null && (
                        <span className={`badge ${entry.running ? 'on' : 'off'}`}>{t(entry.running ? 'guest.running' : 'guest.stopped')}</span>
                      )}
                      <Icon name="arrow" className="go" />
                    </div>
                  );
                })}
              </div>
            ),
        )}
      </div>
      <p className="palette-foot" aria-hidden="true">
        <kbd>{'↑'}</kbd>
        <kbd>{'↓'}</kbd>
        {t('search.keys')}
      </p>
    </dialog>
  );
}
