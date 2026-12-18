import { useState } from 'react';
import { ApiError } from '../../api/client';
import type { TaskView, TunnelState, TunnelView } from '../../api/network-types';
import { useT } from '../../i18n';
import { Button, Problem, Status, type Tone } from '../../ui';
import type { LoadedNetwork } from './NetworkArea';
import { ConfirmOp, TaskProgress, useNames, Working } from './parts';

const TONES: Record<TunnelState, Tone> = { healthy: 'on', degraded: 'warn', down: 'bad', inactive: 'off', unknown: 'off' };

export function TunnelStatus({ state }: { state: TunnelState }) {
  const t = useT();
  return <Status tone={TONES[state]}>{t(`net.cf.state.${state}`)}</Status>;
}

/** Instala o `cloudflared` deste túnel na máquina dele. Se já houver outro, pergunta antes. */
export function InstallTunnel({ net, tunnel }: { net: LoadedNetwork; tunnel: TunnelView }) {
  const t = useT();
  const names = useNames(net.view);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [other, setOther] = useState<string | null>(null);
  const [task, setTask] = useState<TaskView | null>(null);
  const { id, place, state } = tunnel;
  if (id === null || place.kind !== 'guest' || !net.view.editable) return null;
  const { vmid } = place;
  const name = names.guest(vmid);
  const op = (replace: boolean) => ({ op: 'run_guest_task', vmid, task: { task: 'install_cloudflared', tunnel: id, replace } }) as const;

  function refused(problem: ApiError) {
    if (problem.code !== 'network.other_tunnel') return false;
    setTask(null);
    setOther(problem.detail ?? t('app.unknown'));
    return true;
  }

  async function install() {
    setBusy(true);
    setError(null);
    try {
      const reply = await net.change(op(false));
      if (reply.reply === 'task') setTask(reply.task);
    } catch (problem) {
      if (!(problem instanceof ApiError && refused(problem))) setError(problem);
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      {state !== 'healthy' && task?.state !== 'running' && (
        <Button disabled={busy} onClick={() => void install()}>
          {t('net.cf.install', { name })}
        </Button>
      )}
      {busy && <Working />}
      {error != null && <Problem error={error} />}
      {task && <TaskProgress key={task.id} net={net} start={task} name={name} onRefused={refused} />}
      {other !== null && (
        <ConfirmOp
          net={net}
          op={op(true)}
          title={t('net.cf.replace_title', { name })}
          text={t('net.cf.replace_text', { name, other })}
          action={t('net.cf.replace')}
          danger
          onClose={() => setOther(null)}
          onDone={(reply) => reply.reply === 'task' && setTask(reply.task)}
        />
      )}
    </>
  );
}
