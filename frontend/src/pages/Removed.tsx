import { Link } from 'react-router';
import { useT } from '../i18n';

export function Removed() {
  const t = useT();
  return (
    <>
      <h1>{t('guest.removed')}</h1>
      <p>
        <Link to="/machines">{t('guest.back')}</Link>
      </p>
    </>
  );
}
