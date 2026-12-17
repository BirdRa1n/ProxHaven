import { type ReactNode, useEffect, useRef, useState } from 'react';
import { ApiError, api } from '../api/client';
import type { GuestRef, PowerAction } from '../api/types';
import { useT } from '../i18n';
import { Button, Confirm, Problem } from '../ui';

const POLL_MS = 1000;
const RETRYABLE = ['network', 'pve.unreachable'];

type State =
  | { kind: 'idle' }
  | { kind: 'running' | 'done'; action: PowerAction }
  | { kind: 'failed'; action: PowerAction; error: unknown };

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** Acompanha a tarefa até o fim. Uma falha passageira de rede não significa que a ação falhou. */
async function finish(task: string, isCurrent: () => boolean) {
  while (isCurrent()) {
    try {
      const status = await api.task(task);
      if (!status.running) {
        if (status.ok !== true) throw new ApiError('pve.error', status.message ?? undefined);
        return;
      }
    } catch (error) {
      if (!(error instanceof ApiError && RETRYABLE.includes(error.code))) throw error;
    }
    await wait(POLL_MS);
  }
}

export function usePower({ node, kind, vmid }: GuestRef) {
  const [state, setState] = useState<State>({ kind: 'idle' });
  // Só a ação mais recente atualiza a tela; sair da tela encerra o acompanhamento.
  const latest = useRef(0);
  useEffect(
    () => () => {
      latest.current = -1;
    },
    [],
  );

  async function run(action: PowerAction) {
    const id = (latest.current = Math.max(0, latest.current) + 1);
    const isCurrent = () => latest.current === id;
    setState({ kind: 'running', action });
    try {
      const { task } = await api.power({ node, kind, vmid }, action);
      await finish(task, isCurrent);
      if (isCurrent()) setState({ kind: 'done', action });
    } catch (error) {
      if (isCurrent()) setState({ kind: 'failed', action, error });
    }
  }
  return { state, run };
}

type Power = ReturnType<typeof usePower>;

export function PowerButtons({ power, name, running }: { power: Power; name: string; running: boolean }) {
  const t = useT();
  const [asking, setAsking] = useState<PowerAction | null>(null);
  const busy = power.state.kind === 'running' ? power.state.action : null;
  const button = (action: PowerAction, enabled: boolean): ReactNode => (
    <Button
      key={action}
      variant={action === 'stop' ? 'danger' : 'secondary'}
      disabled={!enabled}
      onClick={() => (action === 'start' ? void power.run(action) : setAsking(action))}
    >
      {t(`action.${action}`)}
    </Button>
  );
  return (
    <>
      {running
        ? // Forçar a parada continua disponível durante um desligamento que travou.
          [button('shutdown', !busy), button('reboot', !busy), button('stop', busy !== 'stop')]
        : button('start', !busy)}
      {asking && (
        <Confirm
          title={t(`action.confirm.${asking}`, { name })}
          text={t(`action.effect.${asking}`)}
          action={t(`action.${asking}`)}
          danger={asking === 'stop'}
          onCancel={() => setAsking(null)}
          onConfirm={() => {
            setAsking(null);
            void power.run(asking);
          }}
        />
      )}
    </>
  );
}

export function PowerStatus({ state }: { state: State }) {
  const t = useT();
  if (state.kind === 'idle') return null;
  if (state.kind === 'failed') return <Problem title={t(`action.failed.${state.action}`)} error={state.error} />;
  return (
    <p className={`notice ${state.kind === 'done' ? 'good' : ''}`} role="status">
      {t(`action.${state.kind === 'done' ? 'done' : 'progress'}.${state.action}`)}
    </p>
  );
}
