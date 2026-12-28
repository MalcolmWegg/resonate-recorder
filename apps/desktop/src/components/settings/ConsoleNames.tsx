import { useEffect, useState } from 'react';
import type { Bridges, ConsoleSettings } from '../../ipc/bridges';
import { useTransportStore } from '../../stores/transportStore';
import { Row, Section, Switch } from './BridgeParts';

const SURE_MS = 4000;

interface Props {
  state: Bridges;
  change: (part: Partial<ConsoleSettings>) => void;
  takeNames: () => void;
}

/** Track names and colours from the console. */
export function ConsoleNames({ state, change, takeNames }: Props) {
  const { on, names, colors } = state.settings.console;
  const { health, named } = state.status.console;
  const recording = useTransportStore((s) => s.transport === 'recording');
  const [sure, setSure] = useState(false);
  useEffect(() => {
    if (!sure) return;
    const timer = setTimeout(() => setSure(false), SURE_MS);
    return () => clearTimeout(timer);
  }, [sure]);
  return (
    <Section title="TRACK NAMES AND COLOURS">
      <Row label="TAKE THE NAMES FROM THE CONSOLE">
        <Switch label="TAKE THE NAMES FROM THE CONSOLE" on={names} onChange={(next) => change({ names: next })} />
      </Row>
      <Row label="TAKE THE COLOURS FROM THE CONSOLE">
        <Switch label="TAKE THE COLOURS FROM THE CONSOLE" on={colors} onChange={(next) => change({ colors: next })} />
      </Row>
      <div className="text-text-secondary">
        Tracks without a name of their own get the console&apos;s, and follow it. Names you typed stay. While you
        record, nothing changes.
      </div>
      {on && health.connected && (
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
      )}
    </Section>
  );
}
