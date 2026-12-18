import { useState } from 'react';
import type { Choice, Finding } from '../../api/network-types';
import { useT } from '../../i18n';
import { Problem } from '../../ui';
import type { LoadedNetwork } from './NetworkArea';
import { useNames, useRun } from './parts';

/** Descrição de uma diferença, com o lugar em que foi encontrada e a linha exata. */
export function useFindingText(net: LoadedNetwork) {
  const t = useT();
  const names = useNames(net.view);
  return ({ what, place }: Finding) => {
    const values = 'protocol' in what ? { ...what, protocol: t(`protocol.${what.protocol}`) } : what;
    const host = net.view.takeover.places.find((p) => p.place.kind === 'host')?.name ?? t('net.peer.host');
    return {
      title: t(`net.switch.finding.${what.code}`, values),
      where: place && t('net.switch.found_at', { name: place.kind === 'vps' ? names.vps(place.id) : host }),
    };
  };
}

export function Findings({ net }: { net: LoadedNetwork }) {
  const t = useT();
  const { findings } = net.view.takeover;
  if (findings.length === 0) return <p>{t('net.switch.no_findings')}</p>;
  return (
    <section>
      <h3>{t('net.switch.findings')}</h3>
      <p className="muted">{t('net.switch.findings_hint')}</p>
      <div className="list divided findings">
        {findings.map((finding) => (
          <div key={finding.id}>
            <Decision net={net} finding={finding} />
          </div>
        ))}
      </div>
    </section>
  );
}

function Decision({ net, finding }: { net: LoadedNetwork; finding: Finding }) {
  const t = useT();
  const { title, where } = useFindingText(net)(finding);
  const { error, run } = useRun(net);
  // Mostra a escolha na hora. Os botões não travam, para as setas do teclado continuarem funcionando.
  const [picked, setPicked] = useState<Choice | null>(null);
  async function pick(choice: Choice) {
    setPicked(choice);
    await run({ op: 'decide', finding: finding.id, choice });
    setPicked((latest) => (latest === choice ? null : latest));
  }
  return (
    <fieldset>
      <legend>{title}</legend>
      {where && <div className="muted">{where}</div>}
      {finding.line && <code className="code">{finding.line}</code>}
      <div className="choices">
        {finding.choices.map((choice) => (
          <label key={choice} className="check">
            <input
              type="radio"
              name={`finding-${finding.id}`}
              checked={(picked ?? finding.choice) === choice}
              onChange={() => void pick(choice)}
            />
            <span>
              {t(`net.switch.choice.${choice}`)} <span className="hint">{t(`net.switch.choice_hint.${choice}`)}</span>
            </span>
          </label>
        ))}
      </div>
      {error != null && <Problem error={error} />}
    </fieldset>
  );
}
