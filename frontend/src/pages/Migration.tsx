import { useCallback, useEffect, useState } from 'react';
import { api } from '../api/client';
import type { Entity, Issue, MigrationReport } from '../api/types';
import { useT } from '../i18n';
import { Button, Card, Loading, Problem } from '../ui';

const ENTITIES: Entity[] = ['vps', 'rules', 'guests', 'tunnels', 'routes', 'credentials', 'sites'];

export function Migration() {
  const t = useT();
  const [report, setReport] = useState<MigrationReport | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(true);

  const run = useCallback(() => {
    setBusy(true);
    setError(null);
    api
      .migration()
      .then(setReport, (problem: unknown) => {
        setReport(null);
        setError(problem);
      })
      .finally(() => setBusy(false));
  }, []);
  useEffect(run, [run]);

  return (
    <>
      <header className="page-head">
        <div>
          <h1>{t('migration.title')}</h1>
          <p className="muted">{t('migration.intro')}</p>
        </div>
        <Button onClick={run} disabled={busy}>
          {t('migration.run')}
        </Button>
      </header>
      {error != null && <Problem error={error} />}
      {!report && !error && <Loading />}
      {report && (
        <div className="row">
          <Counts report={report} />
          <Issues issues={report.issues} />
        </div>
      )}
    </>
  );
}

function Counts({ report }: { report: MigrationReport }) {
  const t = useT();
  return (
    <Card title={t('migration.total')}>
      <table>
        <thead>
          <tr>
            <th scope="col">{t('migration.type')}</th>
            <th scope="col" className="num">
              {t('migration.total')}
            </th>
            <th scope="col" className="num">
              {t('migration.ready')}
            </th>
          </tr>
        </thead>
        <tbody>
          {ENTITIES.map((entity) => {
            const count = report.counts[entity];
            return (
              count && (
                <tr key={entity}>
                  <td>{t(`migration.entity.${entity}`)}</td>
                  <td className="num">{count.total}</td>
                  <td className="num">{count.ready}</td>
                </tr>
              )
            );
          })}
        </tbody>
      </table>
    </Card>
  );
}

function Issues({ issues }: { issues: Issue[] }) {
  const t = useT();
  const groups = new Map<Issue['code'], Issue[]>();
  for (const issue of issues) groups.set(issue.code, [...(groups.get(issue.code) ?? []), issue]);
  const describe = ({ code, ...values }: Issue) =>
    t(`migration.issue.${code}.item`, 'entity' in values ? { ...values, type: t(`migration.entity.${values.entity}`) } : values);
  return (
    <Card title={t('migration.issues')} className="wide">
      {issues.length === 0 && <p className="muted">{t('migration.no_issues')}</p>}
      <div className="list divided" data-issues="">
        {[...groups].map(([code, list]) => (
          <section key={code}>
            <h3>{t(`migration.issue.${code}.title`)}</h3>
            <ul>
              {list.map((issue) => {
                const text = describe(issue);
                return (
                  <li key={JSON.stringify(issue)} className="muted">
                    {text}
                  </li>
                );
              })}
            </ul>
          </section>
        ))}
      </div>
    </Card>
  );
}
