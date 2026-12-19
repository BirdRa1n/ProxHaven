import { type FormEvent, useCallback, useEffect, useState } from 'react';
import { useAction, usePolled } from '../api/polled';
import { isCode, tools } from '../api/tools';
import type { DockerChange, DockerContainer, DockerImage, DockerOverview, DockerStats, Pull } from '../api/tools-types';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { Button, Card, Confirm, Dialog, Loading, Meter, Problem, Status, type Tone } from '../ui';
import { COLORS } from '../ui/colors';

const REFRESH_MS = 10_000;
const PULL_MS = 2_000;

/** Docker de um container. Ver é livre para administradores; mudar pede a liberação. */
export function Docker({ vmid }: { vmid: number }) {
  const t = useT();
  const { data, error, reload } = usePolled(
    useCallback((options) => tools.docker(vmid, options), [vmid]),
    REFRESH_MS,
  );
  if (isCode(error, 'docker.missing')) return <p className="notice">{t('errors.docker.missing')}</p>;
  if (!data) return error == null ? <Loading /> : <Problem error={error} onRetry={() => void reload()} />;
  return (
    <>
      {error != null && <Problem error={error} onRetry={() => void reload()} />}
      <Containers vmid={vmid} data={data} onChange={() => void reload()} />
      <Images vmid={vmid} data={data} onChange={() => void reload()} />
      <Disk data={data} />
    </>
  );
}

function tone({ state, health }: DockerContainer): Tone {
  if (state === 'running') return health === 'unhealthy' ? 'bad' : health === 'starting' ? 'warn' : 'on';
  return state === 'restarting' || state === 'dead' ? 'bad' : state === 'paused' ? 'warn' : 'off';
}

function Containers({ vmid, data, onChange }: { vmid: number; data: DockerOverview; onChange: () => void }) {
  const t = useT();
  const stats = usePolled(
    useCallback((options) => tools.dockerStats(vmid, options), [vmid]),
    REFRESH_MS,
  );
  const [logs, setLogs] = useState<DockerContainer | null>(null);
  const [stopping, setStopping] = useState<DockerContainer | null>(null);
  const { busy, error, run } = useAction();
  async function change(op: DockerChange) {
    const ok = await run(() => tools.dockerChange(vmid, op));
    if (ok) setStopping(null);
    onChange();
  }
  const usage = (c: DockerContainer): DockerStats | undefined => stats.data?.find((s) => s.id === c.id || c.id.startsWith(s.id));
  return (
    <Card title={t('docker.containers')} icon="box" aside={<span className="muted">{t('docker.version', { version: data.version })}</span>}>
      {error != null && !stopping && <Problem error={error} />}
      {data.containers.length === 0 && <p className="muted">{t('docker.no_containers')}</p>}
      {data.containers.length > 0 && (
        <div className="table-scroll">
          <table className="docker-table">
            <thead>
              <tr>
                <th scope="col">{t('docker.name')}</th>
                <th scope="col">{t('home.state')}</th>
                <th scope="col" className="num">
                  {t('metric.cpu')}
                </th>
                <th scope="col" className="num">
                  {t('metric.memory')}
                </th>
                <th scope="col" className="num">
                  {t('docker.traffic')}
                </th>
                <th scope="col">{t('docker.ports')}</th>
                <th scope="col">
                  <span className="sr-only">{t('files.actions')}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {data.containers.map((c) => {
                const used = usage(c);
                const running = c.state === 'running';
                const action = (key: string) => ({ 'aria-label': t(`docker.${key}_name`, { name: c.name }), disabled: busy, children: t(`docker.${key}`) });
                return (
                  <tr key={c.id}>
                    <td>
                      <span className="strong">{c.name}</span>
                      <span className="sub">{c.image}</span>
                      {c.project && <span className="sub">{t('docker.project', { name: c.project })}</span>}
                    </td>
                    <td>
                      <Status tone={tone(c)}>{t(`docker.state.${c.state}`, { defaultValue: c.state })}</Status>
                      <span className="sub">{c.status}</span>
                    </td>
                    <td className="num">{running && used ? fmt.percent(used.cpu / 100) : '–'}</td>
                    <td className="num nowrap">{running && used ? used.memory : '–'}</td>
                    <td className="num nowrap">{running && used ? used.network : '–'}</td>
                    <td className="ports">{c.ports || '–'}</td>
                    <td>
                      <div className="actions tight">
                        {!running && <Button {...action('start')} onClick={() => void change({ op: 'start', id: c.id })} />}
                        {running && <Button {...action('restart')} onClick={() => void change({ op: 'restart', id: c.id })} />}
                        {running && <Button {...action('stop')} onClick={() => setStopping(c)} />}
                        <Button {...action('logs')} disabled={false} onClick={() => setLogs(c)} />
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {logs && <Logs vmid={vmid} container={logs} onClose={() => setLogs(null)} />}
      {stopping && (
        <Confirm
          title={t('docker.stop_title', { name: stopping.name })}
          text={t('docker.stop_text')}
          action={t('docker.stop')}
          danger
          busy={busy}
          onCancel={() => setStopping(null)}
          onConfirm={() => void change({ op: 'stop', id: stopping.id })}
        >
          {error != null && <Problem error={error} />}
        </Confirm>
      )}
    </Card>
  );
}

function Logs({ vmid, container, onClose }: { vmid: number; container: DockerContainer; onClose: () => void }) {
  const t = useT();
  const { data, error, reload } = usePolled(useCallback(() => tools.dockerLogs(vmid, container.id), [vmid, container.id]));
  return (
    <Dialog title={t('docker.logs_name', { name: container.name })} className="wide" onCancel={onClose}>
      {error != null && <Problem error={error} />}
      {data == null && error == null && <Loading />}
      {data != null && (
        // Abre no fim, onde estão as linhas mais novas.
        <pre className="code logs" tabIndex={0} ref={(e) => void e?.scrollTo?.(0, e.scrollHeight)}>
          {data || t('docker.no_logs')}
        </pre>
      )}
      <div className="dialog-actions after">
        <Button onClick={() => void reload()}>{t('docker.reload')}</Button>
        <Button onClick={onClose}>{t('app.close')}</Button>
      </div>
    </Dialog>
  );
}

function Images({ vmid, data, onChange }: { vmid: number; data: DockerOverview; onChange: () => void }) {
  const t = useT();
  const [name, setName] = useState('');
  const [removing, setRemoving] = useState<DockerImage | 'unused' | null>(null);
  const [freed, setFreed] = useState<string | null>(null);
  const { busy, error, run } = useAction();
  const { pull, watch } = usePull(vmid, onChange);

  const download = (image: string) =>
    run(async () => {
      await tools.dockerChange(vmid, { op: 'pull', image });
      watch(image);
    });
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (await download(name.trim())) setName('');
  }
  async function remove() {
    const op: DockerChange = removing === 'unused' ? { op: 'prune' } : { op: 'remove_image', id: (removing as DockerImage).id };
    const ok = await run(async () => setFreed((await tools.dockerChange(vmid, op))?.freed ?? null));
    if (!ok) return;
    setRemoving(null);
    onChange();
  }
  const unused = data.images.some((i) => i.used_by === 0);
  return (
    <Card
      title={t('docker.images')}
      icon="memory"
      aside={
        unused && (
          <Button variant="danger" onClick={() => setRemoving('unused')}>
            {t('docker.prune')}
          </Button>
        )
      }
    >
      <form className="inline-form" onSubmit={(e) => void submit(e)}>
        <input aria-label={t('docker.image_name')} placeholder="nginx:latest" value={name} onChange={(e) => setName(e.target.value)} spellCheck={false} autoCapitalize="none" required />
        <Button type="submit" disabled={busy || pull?.running}>
          {t('docker.pull')}
        </Button>
      </form>
      {pull && <PullStatus pull={pull} />}
      {error != null && !removing && <Problem error={error} />}
      {freed && (
        <p className="notice good" role="status">
          {t('docker.freed', { size: freed })}
        </p>
      )}
      {data.images.length === 0 && <p className="muted">{t('docker.no_images')}</p>}
      {data.images.length > 0 && (
        <div className="table-scroll after">
          <table className="docker-table">
            <thead>
              <tr>
                <th scope="col">{t('docker.name')}</th>
                <th scope="col" className="num">
                  {t('files.size')}
                </th>
                <th scope="col">{t('docker.created')}</th>
                <th scope="col">{t('docker.used_by')}</th>
                <th scope="col">
                  <span className="sr-only">{t('files.actions')}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {data.images.map((i) => (
                <tr key={`${i.id} ${i.name}`}>
                  <td className="path">{i.name ?? <span className="muted">{t('docker.unnamed')}</span>}</td>
                  <td className="num nowrap">{i.size}</td>
                  <td className="nowrap">{i.created}</td>
                  <td>{i.used_by > 0 ? t('docker.containers_count', { count: i.used_by }) : t('docker.nobody')}</td>
                  <td>
                    <div className="actions tight">
                      {i.name && (
                        <Button disabled={busy || pull?.running} aria-label={t('docker.update_name', { name: i.name })} onClick={() => void download(i.name!)}>
                          {t('docker.update')}
                        </Button>
                      )}
                      {i.used_by === 0 && (
                        <Button variant="danger" aria-label={t('docker.remove_name', { name: i.name ?? t('docker.unnamed') })} onClick={() => setRemoving(i)}>
                          {t('app.remove')}
                        </Button>
                      )}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {removing && (
        <Confirm
          title={removing === 'unused' ? t('docker.prune_title') : t('docker.remove_title', { name: removing.name ?? t('docker.unnamed') })}
          text={t(removing === 'unused' ? 'docker.prune_text' : 'docker.remove_text')}
          action={t(removing === 'unused' ? 'docker.prune' : 'app.remove')}
          danger
          busy={busy}
          onCancel={() => setRemoving(null)}
          onConfirm={() => void remove()}
        >
          {error != null && <Problem error={error} />}
        </Confirm>
      )}
    </Card>
  );
}

/** Acompanha o download de uma imagem, inclusive um que já estava em andamento ao abrir a tela. */
function usePull(vmid: number, onDone: () => void) {
  const [pull, setPull] = useState<Pull | null>(null);
  const running = pull?.running ?? false;
  useEffect(() => {
    let current = true;
    const read = async () => {
      const now = await tools.dockerPull(vmid, { background: true }).catch(() => undefined);
      if (!current || now === undefined) return;
      // Um download antigo, já encerrado, só interessa a quem estava acompanhando.
      if (now?.running || running) setPull(now);
      if (running && !now?.running) onDone();
    };
    if (!running) {
      void read();
      return () => {
        current = false;
      };
    }
    const timer = setInterval(() => void read(), PULL_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
    // `onDone` muda a cada desenho da tela e não pode recomeçar a contagem.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [vmid, running]);
  const watch = (image: string) => setPull({ image, running: true, ok: null, last: '' });
  return { pull, watch };
}

function PullStatus({ pull }: { pull: Pull }) {
  const t = useT();
  const state = pull.running ? 'running' : pull.ok ? 'done' : 'failed';
  return (
    <div className={`notice ${pull.running ? '' : pull.ok ? 'good' : 'bad'}`} role="status">
      <p>{t(`docker.pull_state.${state}`, { image: pull.image })}</p>
      {pull.last && <code>{pull.last}</code>}
      {state === 'done' && <p className="muted">{t('docker.recreate')}</p>}
    </div>
  );
}

/** `12.3GB (45%)` → 0,45. */
const reclaimable = (text: string) => Number(/\((\d+)%\)/.exec(text)?.[1] ?? 0) / 100;

function Disk({ data }: { data: DockerOverview }) {
  const t = useT();
  return (
    <Card title={t('docker.disk')} icon="server">
      <ul className="list">
        {data.disk.map((d) => (
          <li key={d.kind}>
            <div className="card-head storage-head">
              <span>{t(`docker.disk_kind.${d.kind.toLowerCase().replaceAll(' ', '_')}`, { defaultValue: d.kind })}</span>
              <span className="muted">{t('docker.reclaimable', { size: d.size, free: d.reclaimable })}</span>
            </div>
            <Meter value={reclaimable(d.reclaimable)} color={COLORS.disk} />
          </li>
        ))}
      </ul>
    </Card>
  );
}
