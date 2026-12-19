import { type FormEvent, useCallback, useState } from 'react';
import { useAction, usePolled } from '../api/polled';
import { tools } from '../api/tools';
import type { Place, TrashEntry } from '../api/tools-types';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { Button, Confirm, Dialog, Field, Loading, Problem, Status } from '../ui';
import { nameOf } from './paths';

/** Lixeira do disco onde está a pasta aberta. */
export function Trash({ place, dir, onClose, onRestored }: { place: Place; dir: string; onClose: () => void; onRestored: () => void }) {
  const t = useT();
  const load = useCallback(() => tools.trashList(place, dir), [place, dir]);
  const { data, error, reload } = usePolled(load);
  const [restoring, setRestoring] = useState<TrashEntry | null>(null);
  const [purging, setPurging] = useState<TrashEntry | 'all' | null>(null);
  const action = useAction();

  async function purge() {
    const id = purging === 'all' ? null : purging!.id;
    if (!(await action.run(() => tools.change(place, { op: 'purge', path: dir, id })))) return;
    setPurging(null);
    void reload();
  }

  return (
    <Dialog title={t('files.trash')} className="wide" onCancel={onClose}>
      <p>{t('files.trash_hint')}</p>
      {!data && (error == null ? <Loading /> : <Problem error={error} onRetry={() => void reload()} />)}
      {data?.entries.length === 0 && <p>{t('files.trash_empty')}</p>}
      {data && data.entries.length > 0 && (
        <ul className="list divided">
          {data.entries.map((entry) => (
            <li key={entry.id} className="entry">
              <div>
                <span className="title-line">
                  <span className="strong">{nameOf(entry.path)}</span>
                  {entry.previous && <Status tone="off">{t('files.previous')}</Status>}
                </span>
                <span className="muted path">{entry.path}</span>
                <span className="muted">
                  {fmt.moment(entry.at * 1000)}
                  {entry.kind === 'file' && ` · ${fmt.bytes(entry.size)}`}
                </span>
              </div>
              <div className="actions">
                <Button onClick={() => setRestoring(entry)} aria-label={t('files.restore_name', { name: nameOf(entry.path) })}>
                  {t('files.restore')}
                </Button>
                <Button variant="danger" onClick={() => setPurging(entry)} aria-label={t('files.purge_name', { name: nameOf(entry.path) })}>
                  {t('files.purge')}
                </Button>
              </div>
            </li>
          ))}
        </ul>
      )}
      <div className="dialog-actions after">
        {data && data.entries.length > 0 && (
          <Button variant="danger" onClick={() => setPurging('all')}>
            {t('files.empty_trash')}
          </Button>
        )}
        <Button onClick={onClose}>{t('app.close')}</Button>
      </div>
      {restoring && (
        <Restore
          place={place}
          entry={restoring}
          onClose={() => setRestoring(null)}
          onDone={() => {
            setRestoring(null);
            void reload();
            onRestored();
          }}
        />
      )}
      {purging && (
        <Confirm
          title={purging === 'all' ? t('files.empty_trash_title') : t('files.purge_title', { name: nameOf(purging.path) })}
          text={t('files.purge_text')}
          action={t(purging === 'all' ? 'files.empty_trash' : 'files.purge')}
          danger
          busy={action.busy}
          onCancel={() => setPurging(null)}
          onConfirm={() => void purge()}
        >
          {action.error != null && <Problem error={action.error} />}
        </Confirm>
      )}
    </Dialog>
  );
}

function Restore({ place, entry, onClose, onDone }: { place: Place; entry: TrashEntry; onClose: () => void; onDone: () => void }) {
  const t = useT();
  // O arquivo atual continua no lugar: a versão anterior volta ao lado dele.
  const [path, setPath] = useState(entry.previous ? `${entry.path}.old` : entry.path);
  const { busy, error, run } = useAction();
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (await run(() => tools.change(place, { op: 'restore', path, id: entry.id }))) onDone();
  }
  return (
    <Dialog title={t('files.restore_name', { name: nameOf(entry.path) })} locked={busy} onCancel={onClose}>
      <form onSubmit={(e) => void submit(e)}>
        <Field label={t('files.restore_to')} hint={entry.previous ? t('files.restore_previous') : undefined}>
          {(props) => <input {...props} value={path} onChange={(e) => setPath(e.target.value)} spellCheck={false} autoCapitalize="none" required />}
        </Field>
        {error != null && <Problem error={error} />}
        <div className="dialog-actions">
          <Button onClick={onClose} disabled={busy}>
            {t('app.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={busy}>
            {t('files.restore')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
