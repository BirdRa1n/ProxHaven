import { type FormEvent, type ReactNode, useEffect, useRef, useState } from 'react';
import { ApiError, api } from '../../api/client';
import { useOverview } from '../../api/live';
import type { Network } from '../../api/network';
import type { NetOp, NetReply, NetworkView, Target, TaskView } from '../../api/network-types';
import { useT } from '../../i18n';
import { Button, Confirm, Dialog, Field, Problem } from '../../ui';

/** Nomes das máquinas e das VPS, em vez de números. */
export function useNames(view: NetworkView | null) {
  const t = useT();
  const { data } = useOverview();
  const guest = (vmid: number) => data?.guests.find((g) => g.vmid === vmid)?.name ?? t('net.guest', { vmid });
  const vps = (id: number) => view?.vps.find((v) => v.id === id)?.name ?? t('net.removed_vps');
  const target = (to: Target) => (to.kind === 'guest' ? guest(to.vmid) : to.ip);
  return { guest, vps, target };
}

/** Envia uma mudança e guarda o andamento e a recusa dela. */
export function useRun(net: Network) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  async function run(op: NetOp): Promise<NetReply | null> {
    setBusy(true);
    setError(null);
    try {
      return await net.change(op);
    } catch (problem) {
      setError(problem);
      return null;
    } finally {
      setBusy(false);
    }
  }
  return { busy, error, run };
}

export function Working() {
  const t = useT();
  return (
    <p className="muted" role="status">
      {t('app.working')}
    </p>
  );
}

/** Botão que faz uma mudança na hora, com o resultado logo abaixo. */
export function OpButton({ net, op, primary, label, disabled, children }: { net: Network; op: NetOp; primary?: boolean; label?: string; disabled?: boolean; children: ReactNode }) {
  const { busy, error, run } = useRun(net);
  return (
    <>
      <Button variant={primary ? 'primary' : 'secondary'} disabled={busy || disabled} aria-label={label} onClick={() => void run(op)}>
        {children}
      </Button>
      {busy && <Working />}
      {error != null && <Problem error={error} />}
    </>
  );
}

interface ConfirmOpProps {
  net: Network;
  op: NetOp;
  title: string;
  text: string;
  action: string;
  danger?: boolean;
  blocked?: boolean;
  children?: ReactNode;
  onClose: () => void;
  onDone?: (reply: NetReply) => void;
}

/** Confirmação que só fecha quando a mudança dá certo. */
export function ConfirmOp({ net, op, children, onClose, onDone, ...texts }: ConfirmOpProps) {
  const { busy, error, run } = useRun(net);
  async function confirm() {
    const reply = await run(op);
    if (!reply) return;
    onClose();
    onDone?.(reply);
  }
  return (
    <Confirm {...texts} busy={busy} onCancel={onClose} onConfirm={() => void confirm()}>
      {children}
      {busy && <Working />}
      {error != null && <Problem error={error} />}
    </Confirm>
  );
}

interface FormDialogProps {
  net: Network;
  title: string;
  hint?: string;
  submit: string;
  op: () => NetOp;
  children: ReactNode;
  blocked?: boolean;
  /** Devolve `true` quando o próprio formulário explica a recusa. */
  onRefused?: (error: ApiError) => boolean;
  onClose: () => void;
  onDone?: (reply: NetReply) => void;
}

/** Formulário em janela. Uma recusa mantém tudo o que foi digitado. */
export function FormDialog({ net, title, hint, submit, op, children, blocked, onRefused, onClose, onDone }: FormDialogProps) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  async function send(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const reply = await net.change(op());
      onClose();
      onDone?.(reply);
    } catch (problem) {
      if (!(problem instanceof ApiError && onRefused?.(problem))) setError(problem);
    } finally {
      setBusy(false);
    }
  }
  return (
    <Dialog title={title} locked={busy} onCancel={onClose}>
      <form onSubmit={(event) => void send(event)}>
        {hint && <p className="hint">{hint}</p>}
        {children}
        {busy && <Working />}
        {error != null && <Problem error={error} />}
        <div className="dialog-actions">
          <Button onClick={onClose} disabled={busy}>
            {t('app.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={busy || blocked}>
            {submit}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

export function PortField({ label, value, onChange }: { label: string; value: string; onChange: (value: string) => void }) {
  return (
    <Field label={label}>
      {(props) => (
        <input {...props} type="number" inputMode="numeric" min={1} max={65535} required value={value} onChange={(e) => onChange(e.target.value)} />
      )}
    </Field>
  );
}

export function TextField({ label, hint, value, onChange, required = true, maxLength, pattern }: { label: string; hint?: string; value: string; onChange: (value: string) => void; required?: boolean; maxLength?: number; pattern?: string }) {
  return (
    <Field label={label} hint={hint}>
      {(props) => (
        <input
          {...props}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          required={required}
          maxLength={maxLength}
          pattern={pattern}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
        />
      )}
    </Field>
  );
}

/** Escolha de máquina pelo nome. `extra` acrescenta opções que não são máquinas. */
export function GuestField({ value, onChange, containers, extra, optional }: { value: string; onChange: (value: string) => void; containers?: boolean; extra?: { value: string; label: string }[]; optional?: string }) {
  const t = useT();
  const { data } = useOverview();
  const guests = (data?.guests ?? []).filter((g) => !g.template && (!containers || g.kind === 'lxc'));
  const known = value === '' || guests.some((g) => String(g.vmid) === value) || extra?.some((o) => o.value === value);
  return (
    <Field label={t('net.machine')}>
      {(props) => (
        <select {...props} required={!optional} value={value} onChange={(e) => onChange(e.target.value)}>
          <option value="">{optional ?? t('net.choose_machine')}</option>
          {!known && <option value={value}>{t('net.guest', { vmid: value })}</option>}
          {guests.map((g) => (
            <option key={g.vmid} value={g.vmid}>
              {g.name}
            </option>
          ))}
          {extra?.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
      )}
    </Field>
  );
}

const TASK_POLL_MS = 1500;

/** Acompanha uma instalação dentro de um container até o fim. */
interface TaskProgressProps {
  net: Network;
  start: TaskView;
  name: string;
  removing?: boolean;
  /** Devolve `true` quando quem iniciou a tarefa explica a recusa. */
  onRefused?: (error: ApiError) => boolean;
}

/** Acompanha uma tarefa pela operação `show_task`, que só lê e não precisa de revisão. */
export function TaskProgress({ net, start, name, removing, onRefused }: TaskProgressProps) {
  const t = useT();
  const [task, setTask] = useState(start);
  const [error, setError] = useState<unknown>(null);
  const { reload } = net;
  // Guardado à parte para que um novo render de quem chamou não reinicie a espera.
  const refused = useRef(onRefused);
  useEffect(() => {
    refused.current = onRefused;
  });
  useEffect(() => {
    if (task.state !== 'running') {
      void reload();
      return;
    }
    let current = true;
    const timer = setTimeout(() => {
      api.changeNetwork({ revision: null, op: { op: 'show_task', id: task.id } }, { background: true }).then(
        (reply) => current && setTask((last) => (reply.reply === 'task' ? reply.task : { ...last })),
        (problem: unknown) => {
          if (!current) return;
          // Uma falha passageira não significa que a instalação parou.
          if (problem instanceof ApiError && problem.code === 'offline') setTask((last) => ({ ...last }));
          else if (!(problem instanceof ApiError && refused.current?.(problem))) setError(problem);
        },
      );
    }, TASK_POLL_MS);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [task, reload]);

  if (error != null) return <Problem error={error} />;
  const failed = task.state === 'failed';
  const title = task.state === 'running' ? (removing ? 'removing' : 'installing') : task.state;
  return (
    <div className={`notice ${failed ? 'bad' : task.state === 'done' ? 'good' : ''}`}>
      <div role={failed ? 'alert' : 'status'}>{t(`net.task.${title}`, { name })}</div>
      {failed && <div className="muted">{t('net.task.failed_hint')}</div>}
      {task.log.length > 0 && (
        <details open={failed}>
          <summary>{t('net.task.log')}</summary>
          <code className="code">{task.log.join('\n')}</code>
        </details>
      )}
    </div>
  );
}
