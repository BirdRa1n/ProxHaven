import { type ReactNode, useState } from 'react';
import { serverNow } from '../../api/client';
import type { Finding, NetOp, PlaceState, PlaceView, Stage } from '../../api/network-types';
import { useT } from '../../i18n';
import { fmt } from '../../i18n/format';
import { Button, Card, Status, type Tone } from '../../ui';
import { Countdown } from './Countdown';
import { Findings, useFindingText } from './Findings';
import { type LoadedNetwork, useLoadedNetwork } from './NetworkArea';
import { ConfirmOp, OpButton } from './parts';
import { PortChecks } from './PortChecks';

const STEPS = ['inspect', 'back_up', 'stop_legacy', 'take'] as const;
type Step = (typeof STEPS)[number];

/** Próxima etapa de cada fase. */
const NEXT: Partial<Record<Stage['stage'], Step>> = {
  idle: 'inspect', undone: 'inspect', inspected: 'back_up', backed_up: 'stop_legacy', stopped: 'take',
};

export function Takeover() {
  const t = useT();
  const net = useLoadedNetwork();
  const { stage, places } = net.view.takeover;
  const next = NEXT[stage.stage];
  return (
    <>
      <header>
        <h1>{t('net.takeover')}</h1>
        <p className="muted">{t('net.switch.intro')}</p>
      </header>
      {/* Com o prazo correndo, a resposta vem antes de tudo. */}
      {places.map(
        (p) =>
          p.state.state === 'trying' && (
            <section key={p.state.until} className="card current">
              <Countdown net={net} place={p} until={p.state.until} />
            </section>
          ),
      )}
      {stage.stage === 'not_needed' && <p className="notice">{t('net.switch.not_needed')}</p>}
      {stage.stage === 'undone' && <p className="notice">{t('net.switch.undone')}</p>}
      {stage.stage === 'done' && <Done net={net} until={stage.undo_until} />}
      {next && (
        <ol className="steps" aria-label={t('net.switch.steps')}>
          {STEPS.map((step, i) => (
            <li key={step} className="card" aria-current={step === next ? 'step' : undefined}>
              <div className="title-line">
                <h2>{`${i + 1}. ${t(`net.switch.step.${step}`)}`}</h2>
                {i < STEPS.indexOf(next) && <Status tone="on">{t('net.switch.step_done')}</Status>}
              </div>
              {step === next && (
                <div className="stack">
                  <p className="muted">{t('net.switch.changes', { text: t(`net.switch.step_text.${step}`) })}</p>
                  <Current net={net} step={step} />
                </div>
              )}
            </li>
          ))}
        </ol>
      )}
    </>
  );
}

function Current({ net, step }: { net: LoadedNetwork; step: Step }) {
  const t = useT();
  const [stopping, setStopping] = useState(false);
  const { findings } = net.view.takeover;
  const again = <OpButton net={net} op={{ op: 'inspect' }}>{t('net.switch.inspect_again')}</OpButton>;
  switch (step) {
    case 'inspect':
      return (
        <div className="actions">
          <OpButton net={net} op={{ op: 'inspect' }} primary>
            {t('net.switch.step.inspect')}
          </OpButton>
        </div>
      );
    case 'back_up': {
      const unaccepted = findings.some((f) => f.what.code === 'sites_not_supported' && f.choice !== 'accept');
      return (
        <>
          <Findings net={net} />
          {unaccepted && <p className="warn-text">{t('net.switch.accept_first')}</p>}
          <div className="actions">
            <OpButton net={net} op={{ op: 'back_up' }} primary disabled={unaccepted}>
              {t('net.switch.step.back_up')}
            </OpButton>
            {again}
          </div>
        </>
      );
    }
    case 'stop_legacy':
      return (
        <div className="actions">
          <Button variant="primary" onClick={() => setStopping(true)}>
            {t('net.switch.step.stop_legacy')}
          </Button>
          {again}
          {stopping && (
            <ConfirmOp
              net={net}
              op={{ op: 'stop_legacy' }}
              title={t('net.switch.stop_confirm')}
              text={t('net.switch.stop_confirm_text')}
              action={t('net.switch.step.stop_legacy')}
              onClose={() => setStopping(false)}
            />
          )}
        </div>
      );
    case 'take':
      return <Places net={net} />;
  }
}

const PLACES: Record<PlaceState['state'], { tone: Tone; label: string }> = {
  legacy: { tone: 'off', label: 'waiting' },
  trying: { tone: 'warn', label: 'trying' },
  taken: { tone: 'on', label: 'taken' },
  rolled_back: { tone: 'warn', label: 'rolled_back' },
};

/** Uma máquina por vez, na ordem indicada pelo servidor. */
function Places({ net }: { net: LoadedNetwork }) {
  const t = useT();
  const { places } = net.view.takeover;
  const current = places.find((p) => p.state.state === 'trying') ?? places.find((p) => p.state.state !== 'taken');
  return (
    <>
      <ul className="list divided">
        {places.map((p) => {
          const { tone, label } = PLACES[p.state.state];
          return (
            <li key={p.place.kind === 'vps' ? p.place.id : 'host'} className="stack">
              <div className="title-line">
                <span className="strong">{p.name}</span>
                <Status tone={tone}>{t(`net.switch.place.${label}`)}</Status>
              </div>
              {p === current && <CurrentPlace net={net} place={p} />}
            </li>
          );
        })}
      </ul>
      {current?.state.state !== 'trying' && (
        <div className="actions">
          <Undo net={net} />
        </div>
      )}
    </>
  );
}

function CurrentPlace({ net, place }: { net: LoadedNetwork; place: PlaceView }) {
  const t = useT();
  const { name, state } = place;
  if (state.state === 'trying') return null;
  const back = state.state === 'rolled_back';
  return (
    <>
      {back && (
        <>
          <p className="notice warn">{t(`net.switch.rolled_back.${state.reason}`, { name })}</p>
          <PortChecks net={net} checks={place.checks} />
        </>
      )}
      <div className="actions">
        <OpButton net={net} op={{ op: 'take', place: place.place }} primary>
          {t(back ? 'net.switch.take_again' : 'net.switch.take', { name })}
        </OpButton>
      </div>
    </>
  );
}

/** Volta ao WG Manager, mostrando antes o que deixa de valer. */
function Undo({ net }: { net: LoadedNetwork }) {
  const t = useT();
  const [asking, setAsking] = useState(false);
  const { changes_since: changes } = net.view.takeover;
  return (
    <>
      <Button variant="danger" onClick={() => setAsking(true)}>
        {t('net.switch.undo')}
      </Button>
      {asking && (
        <ConfirmOp
          net={net}
          op={{ op: 'undo_takeover' }}
          title={t('net.switch.undo_title')}
          text={t('net.switch.undo_text')}
          action={t('net.switch.undo')}
          danger
          onClose={() => setAsking(false)}
        >
          <div className={`notice ${changes.length > 0 ? 'warn' : ''}`}>
            <p>{t(changes.length > 0 ? 'net.switch.undo_lost' : 'net.switch.undo_nothing_lost')}</p>
            {changes.length > 0 && (
              <ul className="bullets">
                {changes.map((change, i) => (
                  <li key={i}>{change}</li>
                ))}
              </ul>
            )}
            <p>{t('net.switch.undo_cloudflare')}</p>
          </div>
        </ConfirmOp>
      )}
    </>
  );
}

function Done({ net, until }: { net: LoadedNetwork; until: number }) {
  const t = useT();
  const [cleaning, setCleaning] = useState(false);
  const { takeover, issues } = net.view;
  const canUndo = serverNow() / 1000 < until;
  const marked = takeover.findings.filter((f) => f.choice === 'remove_later');
  return (
    <>
      {issues.some((i) => i.code === 'legacy_running') && <p className="notice warn">{t('net.switch.legacy_running')}</p>}
      <Card title={t('net.switch.done')}>
        <p>{t('net.switch.done_text')}</p>
        <p className="muted">{t(canUndo ? 'net.switch.undo_until' : 'net.switch.undo_over', { date: fmt.date(until * 1000) })}</p>
        <div className="actions">
          {canUndo ? <Undo net={net} /> : <Button onClick={() => setCleaning(true)}>{t('net.switch.clean_up')}</Button>}
        </div>
      </Card>
      {marked.length > 0 && <Leftovers net={net} findings={marked} />}
      {cleaning && (
        <ConfirmOp
          net={net}
          op={{ op: 'clean_up' }}
          title={t('net.switch.clean_up_title')}
          text={t('net.switch.clean_up_text')}
          action={t('net.switch.clean_up_action')}
          danger
          onClose={() => setCleaning(false)}
        />
      )}
    </>
  );
}

function Leftovers({ net, findings }: { net: LoadedNetwork; findings: Finding[] }) {
  const t = useT();
  const describe = useFindingText(net);
  const [asking, setAsking] = useState(false);
  const op: NetOp = { op: 'remove_leftovers', findings: findings.map((f) => f.id) };
  const items = (detailed: boolean): ReactNode => (
    <ul className="list">
      {findings.map((f) => {
        const { title, where } = describe(f);
        return (
          <li key={f.id}>
            <div>{title}</div>
            {where && <div className="muted">{where}</div>}
            {detailed && f.line && <code className="code">{f.line}</code>}
          </li>
        );
      })}
    </ul>
  );
  return (
    <Card title={t('net.switch.leftovers')}>
      <div className="stack">
        <p className="muted">{t('net.switch.leftovers_text')}</p>
        {items(false)}
        <div className="actions">
          <Button variant="danger" onClick={() => setAsking(true)}>
            {t('net.switch.remove_leftovers')}
          </Button>
        </div>
      </div>
      {asking && (
        <ConfirmOp
          net={net}
          op={op}
          title={t('net.switch.remove_leftovers_title')}
          text={t('net.switch.remove_leftovers_text')}
          action={t('net.switch.remove_leftovers')}
          danger
          onClose={() => setAsking(false)}
        >
          {items(true)}
        </ConfirmOp>
      )}
    </Card>
  );
}
