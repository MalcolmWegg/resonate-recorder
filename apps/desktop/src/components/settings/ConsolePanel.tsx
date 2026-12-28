import { useEffect, useState } from 'react';
import type { Bridges, ConsoleSettings } from '../../ipc/bridges';
import { useTransportStore } from '../../stores/transportStore';
import { Field, HealthLine, Panel, Row } from './BridgeParts';
import { ConsoleKeyRow } from './ConsoleKeyRow';

const SURE_MS = 4000;

interface Props {
  state: Bridges;
  change: (part: Partial<ConsoleSettings>) => void;
  takeNames: () => void;
}

/** Track names and colours from the console, by way of the desktop version of Mixing Station. */
export function ConsolePanel({ state, change, takeNames }: Props) {
  const { on, address, first } = state.settings.console;
  const { health, model, inputs, named } = state.status.console;
  const recording = useTransportStore((s) => s.transport === 'recording');
  const [bad, setBad] = useState(false);
  const [sure, setSure] = useState(false);
  useEffect(() => {
    if (!sure) return;
    const timer = setTimeout(() => setSure(false), SURE_MS);
    return () => clearTimeout(timer);
  }, [sure]);
  const setFirst = (text: string) => {
    const n = Number(text);
    const good = Number.isInteger(n) && n >= 1 && n <= 512;
    setBad(!good);
    if (good) change({ first: n });
  };
  return (
    <Panel title="CONSOLE (MIXING STATION)" on={on} onChange={(next) => change({ on: next })}>
      <div className="text-text-secondary">
        Track names and colours from your console, for example a dLive or an Avantis. Mixing Station runs on
        this computer or another one on the network, as its desktop version, with GLOBAL SETTINGS → API: REST /
        WEBSOCKET switched on. The recorder changes nothing on the console, except the mute group of a REC key if you choose one.
      </div>
      <Field label="ADDRESS OF MIXING STATION" value={address} placeholder="127.0.0.1:8080" onDone={(next) => change({ address: next })} />
      <Field label="INPUT 1 IS CONSOLE CHANNEL" value={String(first)} onDone={setFirst} />
      {bad && <div role="alert" className="text-status-rec">A channel is a number from 1 to 512.</div>}
      <ConsoleKeyRow state={state} change={change} />
      <HealthLine on={on} health={health} showHeard={false} />
      {on && health.connected && (
        <>
          <div>{`${model ?? 'CONSOLE'} · ${inputs} INPUTS · ${named} WITH A NAME`}</div>
          <div className="text-text-secondary">
            Tracks without a name of their own get the console&apos;s, and follow it. Names you typed stay. While
            you record, nothing changes.
          </div>
          <Row label="REPLACE THE NAMES YOU TYPED AS WELL">
            <button
              type="button"
              disabled={recording || named === 0}
              onClick={() => {
                setSure(!sure);
                if (sure) takeNames();
              }}
              className={`hw-key px-3 min-h-[38px] disabled:opacity-40 ${sure ? 'border-status-warn text-status-warn' : ''}`}
            >
              {sure ? 'YES, REPLACE THEM' : 'TAKE ALL NAMES'}
            </button>
          </Row>
        </>
      )}
    </Panel>
  );
}
