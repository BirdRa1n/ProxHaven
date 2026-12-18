import type { PortCheck } from '../../api/network-types';
import { useT } from '../../i18n';
import { Status, type Tone } from '../../ui';
import type { LoadedNetwork } from './NetworkArea';
import { useNames } from './parts';

type Result = 'ok' | 'better' | 'broken' | 'already_down' | 'manual';
const TONES: Record<Result, Tone> = { ok: 'on', better: 'on', broken: 'bad', already_down: 'off', manual: 'warn' };

/** Compara antes e depois. O que já não respondia não conta como falha da troca. */
function compare({ before, after }: PortCheck): Result {
  if (after === 'open') return before === 'closed' ? 'better' : 'ok';
  if (after === 'closed' && before === 'open') return 'broken';
  if (after === 'closed' && before === 'closed') return 'already_down';
  return 'manual';
}

export function PortChecks({ net, checks }: { net: LoadedNetwork; checks: PortCheck[] }) {
  const t = useT();
  const names = useNames(net.view);
  if (checks.length === 0) return null;
  const describe = (id: number) => {
    const f = net.view.forwards.find((x) => x.id === id);
    if (!f) return t('net.switch.unknown_port', { id });
    return t('net.port.short', { port: f.port, protocol: t(`protocol.${f.protocol}`), target: names.target(f.target) });
  };
  return (
    <section>
      <h3>{t('net.switch.checks')}</h3>
      <ul className="list">
        {checks.map((check) => {
          const result = compare(check);
          return (
            <li key={check.forward} className="title-line">
              <span>{describe(check.forward)}</span>
              <Status tone={TONES[result]}>{t(`net.switch.check.${result}`)}</Status>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
