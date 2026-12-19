import { guestPath } from '../api/client';
import type { Alert } from '../api/types';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';

const NETWORK_SCREENS = {
  'network.rule_missing': '/network/ports',
  'network.address_taken': '/network/ports',
  'network.address_outside_lan': '/network/ports',
  'network.vps_silent': '/network/vps',
  'network.tunnel_down': '/network/cloudflare',
  'network.legacy_running': '/network/takeover',
};

export interface AlertText {
  title: string;
  hint: string;
  /** Tela que resolve o aviso, quando há uma. */
  to: string | null;
}

export const alertKey = (a: Alert) => `${a.code} ${a.guest ? guestPath(a.guest) : a.subject}`;

/** Avisos de rede só interessam a quem administra a rede. */
export const isNetworkAlert = (a: Alert) => a.code.startsWith('network.') || a.code === 'migration.issues';

/** Título, explicação e destino de cada aviso, no idioma atual. */
export function useAlertText() {
  const t = useT();
  return (a: Alert): AlertText => {
    const used = t('alert.used', { percent: fmt.percent(a.value) });
    const to = a.guest && `/machines/${guestPath(a.guest)}`;
    switch (a.code) {
      case 'guest.disk_high':
        return { title: t('alert.disk_high', { name: a.subject }), hint: used, to };
      case 'storage.high':
        return { title: t('alert.storage_high', { name: a.subject }), hint: used, to: null };
      case 'guest.should_run':
        return { title: t('alert.should_run', { name: a.subject }), hint: t('alert.should_run_hint'), to };
      case 'migration.issues':
        return { title: t('alert.migration', { count: a.value ?? 0 }), hint: t('alert.migration_hint'), to: '/network/takeover' };
      case 'network.rule_missing':
      case 'network.vps_silent':
      case 'network.tunnel_down':
      case 'network.address_taken':
      case 'network.address_outside_lan':
      case 'network.legacy_running': {
        const key = a.code.replace('network.', 'alert.');
        return { title: t(key, { name: a.subject }), hint: t(`${key}_hint`), to: NETWORK_SCREENS[a.code] };
      }
      // Um aviso de uma versão mais nova ainda mostra de quem se trata.
      default:
        return { title: (a as Alert).subject, hint: '', to: null };
    }
  };
}
