import { useT } from '../i18n';

export function Home() {
  return <h1>{useT()('nav.home')}</h1>;
}
