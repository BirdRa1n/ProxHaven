import { useState } from 'react';
import type { ForwardInput, ForwardView, Path, Protocol } from '../../api/network-types';
import { useT } from '../../i18n';
import { Field } from '../../ui';
import type { LoadedNetwork } from './NetworkArea';
import { FormDialog, GuestField, PortField, TextField, useNames } from './parts';

const ADDRESS = 'address';
const PROTOCOLS: Protocol[] = ['tcp', 'udp', 'both'];
const IPV4 = String.raw`((25[0-5]|2[0-4]\d|1?\d?\d)(\.|$)){4}`;

/** O que a pessoa pode mudar. Serve para perceber que outra pessoa salvou antes. */
const editable = (f: ForwardView) =>
  JSON.stringify([f.vps, f.port, f.protocol, f.target, f.target_port, f.path_fixed && f.path, f.description, f.enabled]);

/** Abre uma porta nova ou edita `forward`. `vmid` já deixa a máquina escolhida. */
export function PortForm({ net, forward, vmid, onClose }: { net: LoadedNetwork; forward?: ForwardView; vmid?: number; onClose: () => void }) {
  const t = useT();
  const names = useNames(net.view);
  const [opened] = useState(forward);
  const target = opened?.target;
  const [vps, setVps] = useState(String(opened?.vps ?? net.view.vps[0]?.id ?? ''));
  const [machine, setMachine] = useState(target ? (target.kind === 'guest' ? String(target.vmid) : ADDRESS) : String(vmid ?? ''));
  const [ip, setIp] = useState(target?.kind === 'address' ? target.ip : '');
  const [port, setPort] = useState(String(opened?.port ?? ''));
  // Enquanto ninguém mexe, a porta na máquina acompanha a da internet.
  const [targetPort, setTargetPort] = useState<string | null>(opened ? String(opened.target_port) : null);
  const [protocol, setProtocol] = useState<Protocol>(opened?.protocol ?? 'tcp');
  const [path, setPath] = useState<Path | ''>(opened?.path_fixed ? opened.path : '');
  const [description, setDescription] = useState(opened?.description ?? '');
  const [enabled, setEnabled] = useState(opened?.enabled ?? true);

  const current = opened && net.view.forwards.find((f) => f.id === opened.id);
  const input = (): ForwardInput => ({
    id: opened?.id ?? null,
    vps: Number(vps),
    port: Number(port),
    protocol,
    target: machine === ADDRESS ? { kind: 'address', ip } : { kind: 'guest', vmid: Number(machine) },
    target_port: Number(targetPort ?? port),
    path: path || null,
    description: description.trim() || null,
    enabled,
  });

  return (
    <FormDialog
      net={net}
      title={opened ? t('net.port.edit_title', { port: opened.port }) : t('net.port.add_title')}
      submit={t(opened ? 'app.save' : 'net.port.submit')}
      op={() => ({ op: 'save_forward', forward: input() })}
      blocked={opened && !current}
      onClose={onClose}
    >
      {opened && !current && <p className="notice warn">{t('net.port.gone')}</p>}
      {current && editable(current) !== editable(opened) && (
        <p className="notice warn">
          {t('net.port.saved_now', {
            line: t('net.port.line', {
              port: current.port,
              protocol: t(`protocol.${current.protocol}`),
              target: names.target(current.target),
              target_port: current.target_port,
            }),
          })}
        </p>
      )}
      <Field label={t('net.vps')}>
        {(props) => (
          <select {...props} required value={vps} onChange={(e) => setVps(e.target.value)}>
            {net.view.vps.map((v) => (
              <option key={v.id} value={v.id}>
                {v.name}
              </option>
            ))}
          </select>
        )}
      </Field>
      <GuestField value={machine} onChange={setMachine} extra={[{ value: ADDRESS, label: t('net.other_device') }]} />
      {machine === ADDRESS && (
        <TextField label={t('net.port.address')} hint={t('net.port.address_hint')} value={ip} onChange={setIp} pattern={IPV4} />
      )}
      <div className="pair">
        <PortField label={t('net.port.public_port')} value={port} onChange={setPort} />
        <PortField label={t('net.port.target_port')} value={targetPort ?? port} onChange={setTargetPort} />
      </div>
      <Field label={t('net.port.protocol')} hint={t('net.port.protocol_hint')}>
        {(props) => (
          <select {...props} value={protocol} onChange={(e) => setProtocol(e.target.value as Protocol)}>
            {PROTOCOLS.map((p) => (
              <option key={p} value={p}>
                {t(`protocol.${p}`)}
              </option>
            ))}
          </select>
        )}
      </Field>
      <TextField label={t('net.port.description')} value={description} onChange={setDescription} required={false} maxLength={60} />
      <details className="more" open={!enabled || path !== '' || undefined}>
        <summary>{t('net.port.advanced')}</summary>
        <Field label={t('net.port.path')} hint={t('net.port.path_hint')}>
          {(props) => (
            <select {...props} value={path} onChange={(e) => setPath(e.target.value as Path | '')}>
              <option value="">{t('net.port.path_auto')}</option>
              <option value="direct">{t('net.port.path_direct')}</option>
              <option value="host">{t('net.port.path_host')}</option>
            </select>
          )}
        </Field>
        <label className="check">
          <input type="checkbox" checked={enabled} onChange={(e) => setEnabled(e.target.checked)} />
          {t('net.port.enabled')}
        </label>
      </details>
    </FormDialog>
  );
}
