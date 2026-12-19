import { useCallback } from 'react';
import { api } from '../api/client';
import { usePolled } from '../api/polled';
import { useSession } from '../api/session';
import { useT } from '../i18n';
import { fmt } from '../i18n/format';
import { Card, Loading, Problem } from '../ui';

/** Últimas entradas da conta, para perceber uma que não foi da própria pessoa. */
export function Account() {
  const t = useT();
  const { me } = useSession();
  const { data, error, reload } = usePolled(useCallback(() => api.logins(), []));
  return (
    <>
      <header className="page-head">
        <div>
          <h1>{t('nav.account')}</h1>
          <p className="muted">{me.userid}</p>
        </div>
      </header>
      <Card title={t('account.logins')} icon="key">
        <p className="muted">{t('account.hint')}</p>
        {!data && (error == null ? <Loading /> : <Problem error={error} onRetry={() => void reload()} />)}
        {data && (
          <div className="table-scroll after">
            <table>
              <thead>
                <tr>
                  <th scope="col">{t('account.when')}</th>
                  <th scope="col">{t('account.address')}</th>
                </tr>
              </thead>
              <tbody>
                {data.map((l, i) => (
                  <tr key={`${l.at} ${i}`}>
                    <td>{fmt.moment(Date.parse(l.at))}</td>
                    <td className="mono path">{l.ip}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>
    </>
  );
}
