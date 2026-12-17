import { useState } from 'react';
import { Link } from 'react-router';
import { useT } from '../../i18n';
import { Button, Card } from '../../ui';
import { ForwardList, stateOf } from './ForwardList';
import { useLoadedNetwork } from './NetworkArea';
import { OpButton } from './parts';
import { PortForm } from './PortForm';

export function Ports() {
  const t = useT();
  const net = useLoadedNetwork();
  const [adding, setAdding] = useState(false);
  const { vps, forwards, editable } = net.view;
  const broken = (id: number) => forwards.some((f) => f.vps === id && ['partial', 'missing'].includes(stateOf(f)));
  return (
    <>
      <header className="page-head">
        <div>
          <h1>{t('net.ports')}</h1>
          <p className="muted">{t('net.port.intro')}</p>
        </div>
        {editable && vps.length > 0 && (
          <Button variant="primary" onClick={() => setAdding(true)}>
            {t('net.port.add')}
          </Button>
        )}
      </header>
      {vps.length === 0 && (
        <div className="notice">
          <p>{t('net.port.no_vps')}</p>
          <Link to="/network/vps">{t('net.server.add')}</Link>
        </div>
      )}
      {vps.map((v) => (
        <Card key={v.id} title={v.name} aside={<span className="muted">{v.address ?? v.host}</span>}>
          <ForwardList net={net} forwards={forwards.filter((f) => f.vps === v.id)} />
          {editable && broken(v.id) && (
            <div className="actions">
              <OpButton net={net} op={{ op: 'reapply', vps: v.id }}>
                {t('net.port.reapply')}
              </OpButton>
            </div>
          )}
        </Card>
      ))}
      {adding && <PortForm net={net} onClose={() => setAdding(false)} />}
    </>
  );
}
