import { useT } from '../i18n';

export function Migration() {
  return <h1>{useT()('migration.title')}</h1>;
}
