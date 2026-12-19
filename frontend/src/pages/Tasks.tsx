import { useEffect, useRef, useState } from 'react';
import { api } from '../api/client';
import type { GuestRow, LogLine, TaskEntry } from '../api/types';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { Card } from '../ui';

const LIST_MS = 5000;
const LOG_MS = 2000;

/** Tipos do Proxmox agrupados pelo que fazem. Um tipo desconhecido aparece como veio. */
const KINDS: Record<string, string> = {
  vzdump: 'backup',
  qmstart: 'start', vzstart: 'start', lxcstart: 'start',
  qmshutdown: 'shutdown', vzshutdown: 'shutdown', lxcshutdown: 'shutdown',
  qmstop: 'stop', vzstop: 'stop', lxcstop: 'stop',
  qmreboot: 'reboot', vzreboot: 'reboot', lxcreboot: 'reboot',
  qmigrate: 'migrate', vzmigrate: 'migrate',
  qmclone: 'clone', vzclone: 'clone',
  qmcreate: 'create', vzcreate: 'create',
  qmdestroy: 'destroy', vzdestroy: 'destroy',
  qmsnapshot: 'snapshot', vzsnapshot: 'snapshot',
  vncproxy: 'console', vncshell: 'console', termproxy: 'console',
  aptupdate: 'update',
  startall: 'startall',
  stopall: 'stopall',
};

/** 12 s, 4 min, 3 h: curto, para caber na coluna. */
function took(seconds: number) {
  if (seconds < 60) return `${Math.max(0, Math.round(seconds))} s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min`;
  return `${Math.floor(seconds / 3600)} h`;
}

function useTasks(node: string) {
  const [state, setState] = useState<{ tasks: TaskEntry[] | null; failed: boolean }>({ tasks: null, failed: false });
  useEffect(() => {
    let current = true;
    const read = () =>
      api.nodeTasks(node).then(
        (tasks) => current && setState({ tasks, failed: false }),
        // Uma falha mantém a lista que já está na tela.
        () => current && setState((s) => ({ ...s, failed: true })),
      );
    void read();
    const timer = setInterval(read, LIST_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [node]);
  return state;
}

/** Lê o registro aos poucos enquanto a tarefa roda, pedindo só as linhas novas. */
function useTaskLog(id: string | null, running: boolean) {
  const [log, setLog] = useState<{ id: string; lines: LogLine[] } | null>(null);
  useEffect(() => {
    if (!id) return;
    let current = true;
    let lines: LogLine[] = [];
    const read = () =>
      api.taskLog(id, lines.length).then(
        (more) => {
          if (!current) return;
          const last = lines.at(-1)?.n ?? 0;
          lines = [...lines, ...more.filter((l) => l.n > last)];
          setLog({ id, lines });
        },
        () => {},
      );
    void read();
    const timer = running ? setInterval(read, LOG_MS) : undefined;
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [id, running]);
  return log?.id === id ? log.lines : null;
}

export function TaskTerminal({ node, guests, className }: { node: string; guests: GuestRow[]; className?: string }) {
  const t = useT();
  const { tasks, failed } = useTasks(node);
  const [chosen, setChosen] = useState<string | null>(null);
  const selected = tasks?.find((x) => x.id === chosen) ?? tasks?.find((x) => x.running) ?? tasks?.[0] ?? null;
  const lines = useTaskLog(selected?.id ?? null, selected?.running ?? false);
  const box = useRef<HTMLDivElement>(null);

  // Acompanha o fim do registro, como um terminal.
  useEffect(() => {
    const el = box.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [lines?.length, selected?.id]);

  const describe = (task: TaskEntry) => {
    const kind = KINDS[task.type];
    const what = kind ? t(`task.kind.${kind}`) : task.type;
    const name = guests.find((g) => g.node === node && String(g.vmid) === task.target)?.name ?? task.target;
    return name ? `${what} · ${name}` : what;
  };
  const state = (task: TaskEntry): [string, string] =>
    task.running ? ['running', t('task.running')] : task.ok ? ['ok', t('task.ok')] : ['failed', t('task.failed')];
  const now = Date.now() / 1000;
  const busy = tasks?.filter((x) => x.running).length ?? 0;

  return (
    <Card
      title={t('task.title')}
      icon="terminal"
      className={`terminal ${className ?? ''}`}
      aside={
        busy > 0 ? (
          <span className="running-now">
            <span className="dot busy" aria-hidden="true" />
            {t('task.running_count', { count: busy })}
          </span>
        ) : (
          <span className="muted">{t('home.server', { name: node })}</span>
        )
      }
    >
      {tasks == null ? (
        <p className="muted empty">{failed ? t('task.failed_load') : t('app.loading')}</p>
      ) : tasks.length === 0 ? (
        <p className="muted empty">{t('task.empty')}</p>
      ) : (
        <div className="terminal-body">
          <ul className="task-list" aria-label={t('task.list')}>
            {tasks.map((task) => {
              const [key, text] = state(task);
              return (
                <li key={task.id}>
                  <button type="button" aria-pressed={task.id === selected?.id} onClick={() => setChosen(task.id)}>
                    <span className="when">{fmt.time(task.start * 1000)}</span>
                    <span className={`state-${key}`}>{text}</span>
                    <span className="what" title={describe(task)}>
                      {describe(task)}
                    </span>
                    <span className="took">{took((task.end ?? now) - task.start)}</span>
                  </button>
                </li>
              );
            })}
          </ul>
          {selected && (
            <div className="log" ref={box} role="log" tabIndex={0} aria-label={t('task.log', { what: describe(selected) })}>
              <p className="prompt" aria-hidden="true">
                <b>{`${selected.user.split('@')[0]}@${node}`}</b>
                {`:~# pvenode task log ${selected.id}`}
              </p>
              {lines == null ? (
                <p className="muted">{t('app.loading')}</p>
              ) : (
                <ol>
                  {lines.map((l) => (
                    <li key={l.n} className={l.t.startsWith('TASK ERROR') ? 'error' : l.t === 'TASK OK' ? 'ok' : undefined}>
                      {l.t}
                    </li>
                  ))}
                </ol>
              )}
              {selected.running && (
                <span className="caret" aria-hidden="true">
                  {'▋'}
                </span>
              )}
            </div>
          )}
        </div>
      )}
    </Card>
  );
}
