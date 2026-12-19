import { useCallback, useEffect, useState } from 'react';
import { useAction, usePolled } from '../api/polled';
import { isCode, tools } from '../api/tools';
import type { Place, TextFile } from '../api/tools-types';
import { useT } from '../i18n';
import { Button, Confirm, Dialog, Loading, Problem } from '../ui';
import { lineEnding, nameOf } from './paths';

/** Arquivo de texto aberto sobre a tela. */
export function Editor({ place, path, onClose, onSaved }: { place: Place; path: string; onClose: () => void; onSaved: () => void }) {
  const t = useT();
  const load = useCallback(() => tools.read(place, path), [place, path]);
  const { data, error, reload } = usePolled(load);
  if (data) {
    // A versão na chave recomeça o texto quando o arquivo é relido.
    return <Text key={data.version} place={place} file={data} onReload={() => void reload()} onClose={onClose} onSaved={onSaved} />;
  }
  return (
    <Dialog title={nameOf(path)} onCancel={onClose}>
      {error == null ? <Loading /> : <Problem error={error} />}
      <div className="dialog-actions after">
        {(isCode(error, 'files.binary') || isCode(error, 'files.too_large')) && (
          <Button variant="primary" onClick={() => void tools.download(place, path)}>
            {t('files.download')}
          </Button>
        )}
        <Button onClick={onClose}>{t('app.close')}</Button>
      </div>
    </Dialog>
  );
}

interface TextProps {
  place: Place;
  file: TextFile;
  onReload: () => void;
  onClose: () => void;
  onSaved: () => void;
}

function Text({ place, file, onReload, onClose, onSaved }: TextProps) {
  const t = useT();
  const ending = lineEnding(file.text);
  const readOnly = file.read_only || ending == null;
  const [saved, setSaved] = useState({ text: file.text.replaceAll('\r\n', '\n'), version: file.version });
  const [text, setText] = useState(saved.text);
  const [leaving, setLeaving] = useState(false);
  const { busy, error, run } = useAction();
  const dirty = text !== saved.text;

  const save = (overwrite: boolean) =>
    run(async () => {
      const version = overwrite ? (await tools.read(place, file.path)).version : saved.version;
      const reply = await tools.write(place, file.path, version, ending === '\r\n' ? text.replaceAll('\n', '\r\n') : text);
      setSaved({ text, version: reply.version });
      onSaved();
    });
  const close = () => (dirty ? setLeaving(true) : onClose());

  useEffect(() => {
    if (!dirty) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [dirty]);

  return (
    <Dialog title={nameOf(file.path)} className="editor" locked={busy || dirty} onCancel={close}>
      <p className="muted path">{file.path}</p>
      {file.read_only && <p className="notice">{t('files.read_only_file')}</p>}
      {!file.read_only && ending == null && <p className="notice">{t('files.mixed_lines')}</p>}
      <textarea
        aria-label={t('files.content_of', { name: nameOf(file.path) })}
        value={text}
        readOnly={readOnly}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
            e.preventDefault();
            if (dirty && !busy && !readOnly) void save(false);
          }
          // O Esc de quem tem algo a perder pergunta antes.
          if (e.key === 'Escape' && dirty) {
            e.preventDefault();
            setLeaving(true);
          }
        }}
        spellCheck={false}
        autoCapitalize="none"
        autoComplete="off"
        wrap="off"
        autoFocus
      />
      {error != null && <Problem error={error} />}
      {isCode(error, 'files.changed') && (
        <div className="actions">
          <Button onClick={onReload}>{t('files.use_theirs')}</Button>
          <Button onClick={() => void save(true)}>{t('files.use_mine')}</Button>
        </div>
      )}
      <div className="dialog-actions">
        <span className="muted grow" role="status">
          {busy ? t('files.saving') : dirty ? t('files.unsaved') : saved.version !== file.version ? t('files.saved') : ''}
        </span>
        <Button onClick={close} disabled={busy}>
          {t('app.close')}
        </Button>
        {!readOnly && (
          <Button variant="primary" disabled={!dirty || busy} onClick={() => void save(false)}>
            {t('app.save')}
          </Button>
        )}
      </div>
      {leaving && (
        <Confirm
          title={t('files.discard_title')}
          text={t('files.discard_text', { name: nameOf(file.path) })}
          action={t('files.discard')}
          danger
          onCancel={() => setLeaving(false)}
          onConfirm={onClose}
        />
      )}
    </Dialog>
  );
}
