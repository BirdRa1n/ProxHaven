import { useState } from 'react';
import type { RouteView, Scheme, Service, TunnelView } from '../../api/network-types';
import { useT } from '../../i18n';
import { Button, Field, Status } from '../../ui';
import { webAddress } from '../webAddress';
import type { LoadedNetwork } from './NetworkArea';
import { ConfirmOp, FormDialog, OpButton, PortField, TextField } from './parts';

const SCHEMES: Scheme[] = ['http', 'https', 'tcp', 'ssh', 'rdp'];

type Asking = { kind: 'add' } | { kind: 'edit' | 'remove' | 'dns'; route: RouteView };

/** Endereços públicos de um túnel, com as ações permitidas para cada um. */
export function RouteList({ net, tunnel }: { net: LoadedNetwork; tunnel: TunnelView }) {
  const t = useT();
  const [asking, setAsking] = useState<Asking | null>(null);
  const close = () => setAsking(null);
  const { id, routes } = tunnel;
  const editable = net.view.editable && id !== null;
  return (
    <>
      {routes.length === 0 && <p className="muted">{t('net.cf.no_routes')}</p>}
      <ul className="list divided">
        {routes.map((r, i) => (
          <li key={`${r.host} ${i}`} className="entry">
            <RouteText route={r} />
            {editable && !r.shadowed && (
              <div className="actions">
                {r.editable && r.dns.state === 'missing' && (
                  <OpButton
                    net={net}
                    op={{ op: 'save_route', route: { tunnel: id, host: r.host, service: r.editable, replace_dns: false } }}
                    label={t('net.cf.fix_dns_named', { host: r.host })}
                  >
                    {t('net.cf.fix_dns')}
                  </OpButton>
                )}
                {r.editable && r.dns.state === 'elsewhere' && (
                  <Button aria-label={t('net.cf.fix_dns_named', { host: r.host })} onClick={() => setAsking({ kind: 'dns', route: r })}>
                    {t('net.cf.fix_dns')}
                  </Button>
                )}
                {r.editable && (
                  <Button aria-label={t('net.cf.edit_route', { host: r.host })} onClick={() => setAsking({ kind: 'edit', route: r })}>
                    {t('net.port.edit')}
                  </Button>
                )}
                <Button aria-label={t('net.cf.remove_route', { host: r.host })} onClick={() => setAsking({ kind: 'remove', route: r })}>
                  {t('app.remove')}
                </Button>
              </div>
            )}
          </li>
        ))}
      </ul>
      {editable && (
        <div className="actions">
          <Button onClick={() => setAsking({ kind: 'add' })}>{t('net.cf.add_route')}</Button>
        </div>
      )}
      {id !== null && asking?.kind === 'add' && <RouteForm net={net} tunnel={id} name={tunnel.name} onClose={close} />}
      {id !== null && asking?.kind === 'edit' && <RouteForm net={net} tunnel={id} name={tunnel.name} route={asking.route} onClose={close} />}
      {id !== null && asking?.kind === 'remove' && <RemoveRoute net={net} tunnel={id} route={asking.route} onClose={close} />}
      {id !== null && asking?.kind === 'dns' && asking.route.editable && asking.route.dns.state === 'elsewhere' && (
        <ConfirmOp
          net={net}
          op={{ op: 'save_route', route: { tunnel: id, host: asking.route.host, service: asking.route.editable, replace_dns: true } }}
          title={t('net.cf.fix_dns_title', { host: asking.route.host })}
          text={t('net.cf.fix_dns_text', { to: asking.route.dns.to })}
          action={t('net.cf.fix_dns_action')}
          onClose={close}
        />
      )}
    </>
  );
}

function RouteText({ route: r }: { route: RouteView }) {
  const t = useT();
  const isPage = !r.editable || r.editable.scheme === 'http' || r.editable.scheme === 'https';
  const link = isPage ? webAddress(r.host) : undefined;
  return (
    <div>
      <div className="title-line">
        {link ? (
          <a className="strong" href={link} target="_blank" rel="noreferrer">
            {r.host}
          </a>
        ) : (
          <span className="strong">{r.host}</span>
        )}
        {r.outside && <Status tone="off">{t('net.cf.outside')}</Status>}
      </div>
      <div className="muted">{t('net.cf.leads_to', { service: r.service })}</div>
      {r.shadowed && <div className="warn-text">{t('net.cf.shadowed')}</div>}
      {!r.editable && <div className="muted">{t('net.cf.not_editable')}</div>}
      {r.dns.state !== 'ok' && (
        <div className={r.dns.state === 'unknown' ? 'muted' : 'warn-text'}>
          {t(`net.cf.dns.${r.dns.state}`, { to: r.dns.state === 'elsewhere' ? r.dns.to : '' })}
        </div>
      )}
    </div>
  );
}

function RemoveRoute({ net, tunnel, route, onClose }: { net: LoadedNetwork; tunnel: number; route: RouteView; onClose: () => void }) {
  const t = useT();
  const [understood, setUnderstood] = useState(false);
  return (
    <ConfirmOp
      net={net}
      op={{ op: 'remove_route', tunnel, host: route.host }}
      title={t('net.cf.remove_route_title', { host: route.host })}
      text={t('net.cf.remove_route_text')}
      action={t('app.remove')}
      danger
      blocked={route.outside && !understood}
      onClose={onClose}
    >
      {route.outside && (
        <label className="check">
          <input type="checkbox" checked={understood} onChange={(e) => setUnderstood(e.target.checked)} />
          {t('net.cf.outside_confirm')}
        </label>
      )}
    </ConfirmOp>
  );
}

/** Quem copia do navegador traz `https://` e a barra do fim. */
const domain = (text: string) => text.trim().replace(/^https?:\/\//i, '').replace(/\/.*$/, '').toLowerCase();

function RouteForm({ net, tunnel, name, route, onClose }: { net: LoadedNetwork; tunnel: number; name: string; route?: RouteView; onClose: () => void }) {
  const t = useT();
  const initial = route?.editable;
  const [host, setHost] = useState(route?.host ?? '');
  const [scheme, setScheme] = useState<Scheme>(initial?.scheme ?? 'http');
  const [serviceHost, setServiceHost] = useState(initial?.host ?? 'localhost');
  const [port, setPort] = useState(String(initial?.port ?? ''));
  // A autorização para trocar o DNS vale só para o endereço que a pessoa viu.
  const [elsewhere, setElsewhere] = useState<{ host: string; to: string } | null>(null);
  const conflict = elsewhere?.host === domain(host) ? elsewhere : null;
  const service: Service = { scheme, host: domain(serviceHost), port: Number(port) };
  return (
    <FormDialog
      net={net}
      title={route ? t('net.cf.edit_route', { host: route.host }) : t('net.cf.route_title', { name })}
      submit={t(conflict ? 'net.cf.dns_submit' : 'app.save')}
      op={() => ({ op: 'save_route', route: { tunnel, host: domain(host), service, replace_dns: conflict !== null } })}
      onRefused={(error) => {
        if (error.code !== 'network.dns_elsewhere') return false;
        setElsewhere({ host: domain(host), to: error.detail ?? t('app.unknown') });
        return true;
      }}
      onClose={onClose}
    >
      {!route && (
        <TextField label={t('net.cf.public_host')} hint={t('net.cf.public_host_hint')} value={host} onChange={setHost} maxLength={253} />
      )}
      <div className="pair">
        <Field label={t('net.cf.scheme')}>
          {(props) => (
            <select {...props} value={scheme} onChange={(e) => setScheme(e.target.value as Scheme)}>
              {SCHEMES.map((s) => (
                <option key={s} value={s}>
                  {s.toUpperCase()}
                </option>
              ))}
            </select>
          )}
        </Field>
        <PortField label={t('net.cf.service_port')} value={port} onChange={setPort} />
      </div>
      <TextField
        label={t('net.cf.service_host')}
        hint={t('net.cf.service_host_hint')}
        value={serviceHost}
        onChange={setServiceHost}
        maxLength={253}
      />
      {conflict && (
        <p className="notice warn" role="alert">
          {t('net.cf.dns_warning', conflict)}
        </p>
      )}
    </FormDialog>
  );
}
