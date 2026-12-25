import { useState } from 'react';
import type { Bridges, OscSettings } from '../../ipc/bridges';
import { Field, HealthLine, Panel, Row, Switch } from './BridgeParts';

const MESSAGES = [
  ['/resonate/record', '/resonate/stop', '/resonate/circle', '/resonate/false_take', '/resonate/wild_track', '/resonate/tone'],
  ['/resonate/slate 1 · 0', '/resonate/pl 1 · 0', '/resonate/scene "24A"', '/resonate/take 3', '/resonate/notes "…"'],
  ['/resonate/track/1/gain -6.0 (dB)', '/resonate/track/1/mute 1', '/resonate/track/1/solo 1', '/resonate/track/1/arm 1', '/resonate/track/1/name "Boom"'],
];

interface Props {
  state: Bridges;
  change: (part: Partial<OscSettings>) => void;
}

export function OscPanel({ state, change }: Props) {
  const osc = state.settings.osc;
  const [bad, setBad] = useState(false);
  const setPort = (text: string) => {
    const port = Number(text);
    const good = Number.isInteger(port) && port >= 1024 && port <= 65535;
    setBad(!good);
    if (good) change({ port });
  };
  const host = osc.network ? (state.address ?? 'THIS COMPUTER') : '127.0.0.1';
  return (
    <Panel title="OSC" on={osc.on} onChange={(on) => change({ on })}>
      <div className="text-text-secondary">
        For TouchOSC, QLab, Bitfocus Companion and the like. Send to {host}:{osc.port}.
      </div>
      <Row label="TAKE MESSAGES FROM THE NETWORK">
        <Switch label="OSC from the network" on={osc.network} onChange={(network) => change({ network })} />
      </Row>
      {osc.network && (
        <div className="text-status-warn">OSC has no password: anyone on this network can roll and stop.</div>
      )}
      <Field label="PORT" value={String(osc.port)} onDone={setPort} />
      {bad && <div role="alert" className="text-status-rec">A port is a number from 1024 to 65535.</div>}
      <Field
        label="TELL TIMECODE, SCENE, TAKE AND STATE TO"
        value={osc.sendTo}
        placeholder="192.168.1.20:9001"
        onDone={(sendTo) => change({ sendTo })}
      />
      <HealthLine on={osc.on} health={state.status.osc} />
      {osc.on && (
        <div className="grid grid-cols-3 gap-2 text-text-secondary">
          {MESSAGES.map((column) => (
            <div key={column[0]} className="flex flex-col gap-0.5">
              {column.map((line) => <code key={line}>{line}</code>)}
            </div>
          ))}
        </div>
      )}
    </Panel>
  );
}
