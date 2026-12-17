import { useT } from '../../i18n';

export function Cloudflare() {
  const t = useT();
  return <h1>{t('net.cloudflare')}</h1>;
}
