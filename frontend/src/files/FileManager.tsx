import { type DragEvent, type FormEvent, useCallback, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import { useAction, usePolled } from '../api/polled';
import { tools } from '../api/tools';
import type { Entry, Folder, Place } from '../api/tools-types';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { Button, Dialog, Field, Icon, Loading, Meter, Problem, Status } from '../ui';
import { Editor } from './Editor';
import { crumbs, join, octal, parentOf } from './paths';
import { Trash } from './Trash';
import { type Upload, useUploads } from './uploads';

const to = (path: string) => `?path=${encodeURIComponent(path)}`;

/** Pastas primeiro, depois pelo nome, com 2 antes de 10. */
const order = (a: Entry, b: Entry) =>
  Number(b.folder) - Number(a.folder) || a.name.localeCompare(b.name, undefined, { numeric: true });

/** Arquivos do servidor ou de um container. A pasta aberta fica no endereço, e o Voltar funciona. */
export function FileManager({ place }: { place: Place }) {
  const t = useT();
  const [search] = useSearchParams();
  const path = search.get('path') || '/';
  const load = useCallback(async () => ({ asked: path, folder: await tools.list(place, path) }), [place, path]);
  const { data, error, reload } = usePolled(load);
  const here = useRef(path);
  here.current = path;
  const uploads = useUploads(
    place,
    useCallback(
      (dir: string) => {
        if (dir === here.current) void reload();
      },
      [reload],
    ),
  );
  const [open, setOpen] = useState<string | null>(null);
  const [item, setItem] = useState<Entry | null>(null);
  const [creating, setCreating] = useState<'folder' | 'file' | null>(null);
  const [trash, setTrash] = useState(false);
  const [over, setOver] = useState(false);
  const [skipped, setSkipped] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  // Enquanto a pasta nova não chega, a anterior não aparece com o endereço errado.
  const folder = data?.asked === path ? data.folder : null;
  const writable = folder != null && !folder.read_only;

  function drop(event: DragEvent) {
    event.preventDefault();
    setOver(false);
    if (!writable) return;
    const items = [...event.dataTransfer.items].filter((i) => i.kind === 'file');
    const folders = items.filter((i) => i.webkitGetAsEntry?.()?.isDirectory);
    setSkipped(folders.length > 0);
    const files = items.length > 0 ? items.filter((i) => !folders.includes(i)).map((i) => i.getAsFile()) : [...event.dataTransfer.files];
    uploads.add(path, files.filter((f) => f != null));
  }

  return (
    <section
      className={`card files ${over && writable ? 'over' : ''}`}
      aria-label={t('files.title')}
      onDragOver={(e) => {
        e.preventDefault();
        setOver(true);
      }}
      onDragLeave={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setOver(false)}
      onDrop={drop}
    >
      <div className="files-head">
        <nav className="crumbs" aria-label={t('files.path')}>
          {crumbs(path).map((c, i, all) => (
            <Link key={c.path} to={to(c.path)} aria-current={i === all.length - 1 ? 'page' : undefined} aria-label={c.path === '/' ? t('files.root') : undefined}>
              {c.name}
            </Link>
          ))}
        </nav>
        <div className="actions">
          <Button variant="primary" disabled={!writable} onClick={() => picker.current?.click()}>
            <Icon name="upload" />
            {t('files.upload')}
          </Button>
          <input
            ref={picker}
            type="file"
            multiple
            hidden
            aria-label={t('files.upload')}
            onChange={(e) => {
              uploads.add(path, [...(e.target.files ?? [])]);
              // Permite escolher o mesmo arquivo de novo.
              e.target.value = '';
            }}
          />
          <Button disabled={!writable} onClick={() => setCreating('folder')}>
            {t('files.new_folder')}
          </Button>
          <Button disabled={!writable} onClick={() => setCreating('file')}>
            {t('files.new_file')}
          </Button>
          <Button onClick={() => setTrash(true)}>
            <Icon name="trash" />
            {t('files.trash')}
          </Button>
        </div>
      </div>
      {skipped && <p className="notice warn">{t('files.no_folders')}</p>}
      <Uploads {...uploads} />
      {error != null && <Problem error={error} onRetry={() => void reload()} />}
      {!folder && error == null && <Loading />}
      {folder && (
        <>
          {folder.read_only && <p className="notice">{t('files.read_only')}</p>}
          {folder.truncated && <p className="notice warn">{t('files.truncated', { count: folder.entries.length })}</p>}
          <Listing key={path} dir={path} folder={folder} onOpen={(e) => setOpen(join(path, e.name))} onItem={setItem} />
          <Space folder={folder} writable={writable} />
        </>
      )}
      {open && <Editor key={open} place={place} path={open} onClose={() => setOpen(null)} onSaved={() => void reload()} />}
      {item && (
        <Item
          place={place}
          dir={path}
          entry={item}
          readOnly={!writable}
          onClose={() => setItem(null)}
          onDone={() => {
            setItem(null);
            void reload();
          }}
        />
      )}
      {creating && (
        <Create
          place={place}
          dir={path}
          kind={creating}
          onClose={() => setCreating(null)}
          onDone={(created) => {
            setCreating(null);
            void reload();
            if (creating === 'file') setOpen(created);
          }}
        />
      )}
      {trash && <Trash place={place} dir={path} onClose={() => setTrash(false)} onRestored={() => void reload()} />}
    </section>
  );
}

function Listing({ dir, folder, onOpen, onItem }: { dir: string; folder: Folder; onOpen: (entry: Entry) => void; onItem: (entry: Entry) => void }) {
  const t = useT();
  const [filter, setFilter] = useState('');
  const text = filter.trim().toLowerCase();
  const shown = folder.entries.filter((e) => e.name.toLowerCase().includes(text)).sort(order);
  return (
    <>
      <input type="search" className="filter" aria-label={t('files.filter')} placeholder={t('files.filter')} value={filter} onChange={(e) => setFilter(e.target.value)} />
      <div className="table-scroll">
        <table className="file-table">
          <thead>
            <tr>
              <th scope="col">{t('files.name')}</th>
              <th scope="col" className="num">
                {t('files.size')}
              </th>
              <th scope="col">{t('files.modified')}</th>
              <th scope="col">{t('files.owner')}</th>
              <th scope="col">{t('files.mode')}</th>
              <th scope="col">
                <span className="sr-only">{t('files.actions')}</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {dir !== '/' && (
              <tr>
                <td colSpan={6}>
                  <Link className="file-name" to={to(parentOf(dir))}>
                    <Icon name="folder" />
                    {t('files.up')}
                  </Link>
                </td>
              </tr>
            )}
            {shown.map((e) => (
              <tr key={e.name}>
                <td>
                  <Name entry={e} dir={dir} onOpen={onOpen} />
                  {e.target && <span className="sub">{t('files.link_to', { target: e.target })}</span>}
                </td>
                <td className="num">{e.kind === 'file' ? fmt.bytes(e.size) : '–'}</td>
                <td className="nowrap">{fmt.moment(e.modified * 1000)}</td>
                <td className="nowrap">{`${e.owner}:${e.group}`}</td>
                <td className="mono">{octal(e.mode)}</td>
                <td className="num">
                  <button type="button" className="icon-button ghost" aria-label={t('files.actions_of', { name: e.name })} title={t('files.actions')} onClick={() => onItem(e)}>
                    <Icon name="dots" />
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {shown.length === 0 && <p className="muted">{text ? t('files.no_match', { text: filter }) : t('files.empty')}</p>}
    </>
  );
}

function Name({ entry, dir, onOpen }: { entry: Entry; dir: string; onOpen: (entry: Entry) => void }) {
  if (entry.folder) {
    return (
      <Link className="file-name strong" to={to(join(dir, entry.name))}>
        <Icon name="folder" />
        {entry.name}
      </Link>
    );
  }
  if (entry.kind === 'other') {
    return (
      <span className="file-name muted">
        <Icon name="file" />
        {entry.name}
      </span>
    );
  }
  return (
    <button type="button" className="file-name" onClick={() => onOpen(entry)}>
      <Icon name="file" />
      {entry.name}
    </button>
  );
}

function Space({ folder, writable }: { folder: Folder; writable: boolean }) {
  const t = useT();
  return (
    <div className="space">
      {folder.total > 0 && (
        <>
          <Meter value={1 - folder.free / folder.total} color="var(--accent)" />
          <span className="muted">{t('files.free', { free: fmt.bytes(folder.free), total: fmt.bytes(folder.total) })}</span>
        </>
      )}
      {writable && <span className="muted drop-hint">{t('files.drop')}</span>}
    </div>
  );
}

function Uploads({ uploads, active, again, cancel, clear }: ReturnType<typeof useUploads>) {
  const t = useT();
  if (uploads.length === 0) return null;
  const part = (u: Upload) => (u.file.size > 0 ? u.sent / u.file.size : u.state === 'done' ? 1 : 0);
  return (
    <div className="uploads">
      <div className="title-line">
        <h3>{t('files.uploads')}</h3>
        <span className="muted grow">{active && t('files.keep_open')}</span>
        {!active && <Button onClick={clear}>{t('files.clear_uploads')}</Button>}
      </div>
      <ul className="list">
        {uploads.map((u) => (
          <li key={u.id}>
            <div className="entry">
              <div>
                <span>{u.file.name}</span>
                <span className="muted" role="status">
                  {t(`files.upload_state.${u.state}`, { percent: fmt.percent(part(u)), size: fmt.bytes(u.file.size) })}
                </span>
              </div>
              <div className="actions">
                {(u.state === 'waiting' || u.state === 'sending') && (
                  <Button aria-label={t('files.cancel_upload', { name: u.file.name })} onClick={() => cancel(u.id)}>
                    {t('app.cancel')}
                  </Button>
                )}
                {u.state === 'exists' && (
                  <>
                    <Button onClick={() => again(u, true)}>{t('files.replace')}</Button>
                    <Button onClick={() => cancel(u.id)}>{t('files.skip')}</Button>
                  </>
                )}
                {u.state === 'failed' && <Button onClick={() => again(u, false)}>{t('app.retry')}</Button>}
              </div>
            </div>
            {u.state === 'sending' && <Meter value={part(u)} color="var(--accent)" />}
            {u.state === 'failed' && <Problem error={u.error} />}
          </li>
        ))}
      </ul>
    </div>
  );
}

function Create({ place, dir, kind, onClose, onDone }: { place: Place; dir: string; kind: 'folder' | 'file'; onClose: () => void; onDone: (path: string) => void }) {
  const t = useT();
  const [name, setName] = useState('');
  const { busy, error, run } = useAction();
  async function submit(event: FormEvent) {
    event.preventDefault();
    const path = join(dir, name);
    const create = () => (kind === 'folder' ? tools.change(place, { op: 'create_folder', path }) : tools.write(place, path, null, ''));
    if (await run(create)) onDone(path);
  }
  return (
    <Dialog title={t(kind === 'folder' ? 'files.new_folder' : 'files.new_file')} locked={busy} onCancel={onClose}>
      <form onSubmit={(e) => void submit(e)}>
        <Field label={t('files.name')}>
          {(props) => <input {...props} value={name} onChange={(e) => setName(e.target.value)} pattern="[^\/]+" spellCheck={false} autoCapitalize="none" required autoFocus />}
        </Field>
        {error != null && <Problem error={error} />}
        <div className="dialog-actions">
          <Button onClick={onClose} disabled={busy}>
            {t('app.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={busy}>
            {t('files.create')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** Tudo que dá para fazer com um item. */
function Item({ place, dir, entry, readOnly, onClose, onDone }: { place: Place; dir: string; entry: Entry; readOnly: boolean; onClose: () => void; onDone: () => void }) {
  const t = useT();
  const path = join(dir, entry.name);
  const [target, setTarget] = useState(path);
  const [mode, setMode] = useState(octal(entry.mode));
  const { busy, error, run } = useAction();
  const go = async (action: () => Promise<unknown>) => {
    if (await run(action)) onDone();
  };
  return (
    <Dialog title={entry.name} locked={busy} onCancel={onClose}>
      <dl className="facts">
        <div>
          <dt>{t('files.owner')}</dt>
          <dd>{`${entry.owner}:${entry.group}`}</dd>
        </div>
        <div>
          <dt>{t('files.modified')}</dt>
          <dd>{fmt.moment(entry.modified * 1000)}</dd>
        </div>
        {entry.kind === 'file' && (
          <div>
            <dt>{t('files.size')}</dt>
            <dd>{fmt.bytes(entry.size)}</dd>
          </div>
        )}
      </dl>
      {readOnly ? (
        <Status tone="off">{t('files.read_only')}</Status>
      ) : (
        <>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void go(() => tools.change(place, { op: 'move', from: path, to: target }));
            }}
          >
            <Field label={t('files.move_to')} hint={t('files.move_hint')}>
              {(props) => <input {...props} value={target} onChange={(e) => setTarget(e.target.value)} pattern="/.+" spellCheck={false} autoCapitalize="none" required />}
            </Field>
            <Button type="submit" disabled={busy || target === path}>
              {t('files.move')}
            </Button>
          </form>
          {entry.kind !== 'link' && (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void go(() => tools.change(place, { op: 'permissions', path, mode: parseInt(mode, 8) }));
              }}
            >
              <Field label={t('files.mode')} hint={t('files.mode_hint')}>
                {(props) => <input {...props} value={mode} onChange={(e) => setMode(e.target.value)} inputMode="numeric" pattern="[0-7]{3,4}" required />}
              </Field>
              <Button type="submit" disabled={busy || mode === octal(entry.mode)}>
                {t('files.change_mode')}
              </Button>
            </form>
          )}
        </>
      )}
      {error != null && <Problem error={error} />}
      <div className="dialog-actions after">
        {!readOnly && (
          <Button variant="danger" disabled={busy} onClick={() => void go(() => tools.change(place, { op: 'trash', path }))}>
            {t('files.to_trash')}
          </Button>
        )}
        {!entry.folder && entry.kind !== 'other' && (
          <Button disabled={busy} onClick={() => void run(() => tools.download(place, path))}>
            <Icon name="download" />
            {t('files.download')}
          </Button>
        )}
        <Button onClick={onClose} disabled={busy}>
          {t('app.close')}
        </Button>
      </div>
    </Dialog>
  );
}
