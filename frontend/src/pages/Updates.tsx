import { useCallback, useEffect, useState } from 'react';
import { usePolled, useAction } from '../api/polled';
import { useSession } from '../api/session';
import { type Updates, updating, updatesApi } from '../api/updates';
import { useT } from '../i18n';
import { Button, Dialog, Icon, Problem } from '../ui';
import { Notes } from '../ui/Notes';

const LATER = 'proxhaven.update.later';
const POLL = 2000;

/** Ao abrir o painel, pergunta se a versão nova deve ser instalada. Depois de adiada, sobra o botão. */
export function UpdateOffer() {
  const { me } = useSession();
  return me.capabilities.updates ? <Offer root={me.capabilities.root} /> : null;
}

function Offer({ root }: { root: boolean }) {
  const t = useT();
  // Sem resposta sobre versões novas, o painel segue como está.
  const { data, set } = usePolled(updatesApi.show);
  const [later, setLater] = useState(() => sessionStorage.getItem(LATER));
  const newest = data?.releases[0]?.version;
  if (!data) return null;
  if (data.installing) return <Installing data={data} version={data.installing} onStopped={set} />;
  if (!newest) return null;
  if (later === newest) {
    return (
      <Button onClick={() => setLater(null)}>
        <Icon name="download" />
        {t('update.available', { version: newest })}
      </Button>
    );
  }
  const postpone = () => {
    sessionStorage.setItem(LATER, newest);
    setLater(newest);
  };
  return <Question data={data} newest={newest} root={root} onStarted={set} onLater={postpone} />;
}

interface QuestionProps {
  data: Updates;
  newest: string;
  root: boolean;
  onStarted: (data: Updates) => void;
  onLater: () => void;
}

function Question({ data, newest, root, onStarted, onLater }: QuestionProps) {
  const t = useT();
  const { busy, error, run } = useAction();
  return (
    <Dialog title={t('update.title')} className="wide" locked={busy} onCancel={onLater}>
      <p>{t('update.intro', { current: data.current, version: newest })}</p>
      {data.failed && (
        <p className="notice bad" role="alert">
          {t('update.failed', { version: data.failed.version, reason: reason(t, data.failed.detail) })}
        </p>
      )}
      <div className="release-notes" tabIndex={0} role="region" aria-label={t('update.notes')}>
        {data.releases.map((release) => (
          <section key={release.version}>
            <h3>{t('update.version', { version: release.version })}</h3>
            <Notes text={release.notes} />
          </section>
        ))}
      </div>
      <p className="muted">{t(root ? 'update.hint' : 'update.root_only')}</p>
      {error != null && <Problem error={error} />}
      <div className="dialog-actions">
        <Button onClick={onLater} disabled={busy}>
          {t('update.later')}
        </Button>
        {root && (
          <Button variant="primary" disabled={busy} onClick={() => void run(async () => onStarted(await updatesApi.start(newest)))}>
            {t('update.now')}
          </Button>
        )}
      </div>
    </Dialog>
  );
}

/** O serviço usa palavras próprias para o que ele mesmo recusa; o resto é a mensagem do sistema. */
function reason(t: ReturnType<typeof useT>, detail: string) {
  return detail === 'sha256' || detail === 'package' ? t(`update.reason.${detail}`) : detail || t('update.reason.unknown');
}

/** Acompanha a instalação. O painel reinicia no fim, e aí a página recarrega na versão nova. */
function Installing({ data, version, onStopped }: { data: Updates; version: string; onStopped: (data: Updates) => void }) {
  const t = useT();
  const { current } = data;
  const check = useCallback(async () => {
    const now = await updatesApi.show({ background: true });
    if (now.current !== current) updating.reload();
    else if (!now.installing) onStopped({ ...now, failed: now.failed ?? { version, detail: '' } });
  }, [current, version, onStopped]);

  useEffect(() => {
    updating.start();
    // Durante o reinício ninguém responde: basta tentar de novo.
    const timer = setInterval(() => void check().catch(() => {}), POLL);
    return () => {
      clearInterval(timer);
      updating.stop();
    };
  }, [check]);

  return (
    <Dialog title={t('update.installing_title')} locked onCancel={() => {}}>
      <p role="status">{t('update.installing', { version })}</p>
      <div className="indeterminate" aria-hidden="true" />
    </Dialog>
  );
}
