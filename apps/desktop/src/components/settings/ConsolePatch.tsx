import { useState } from 'react';
import type { Bridges, ConsolePatchLine, ConsoleSettings } from '../../ipc/bridges';
import { Field, Row, Section } from './BridgeParts';

const LABEL = 'WHAT GOES TO THE RECORDER';

interface Props {
  state: Bridges;
  change: (part: Partial<ConsoleSettings>) => void;
}

const said = (l: ConsolePatchLine) =>
  l.channel === null ? 'NO CHANNEL' : `CH ${l.channel}${l.name ? ` ${l.name}` : ''}`;

/** Which channel of the console comes in on which track. */
export function ConsolePatch({ state, change }: Props) {
  const { on, port, first, firstOutput } = state.settings.console;
  const { health, ports, patch } = state.status.console;
  const [bad, setBad] = useState(false);
  const number = (use: (n: number) => void) => (text: string) => {
    const n = Number(text);
    const good = Number.isInteger(n) && n >= 1 && n <= 512;
    setBad(!good);
    if (good) use(n);
  };
  const known = ports.some((p) => p.id === port);
  return (
    <Section title="WHICH CHANNEL IS WHICH TRACK">
      <Row label={LABEL}>
        <select
          aria-label={LABEL}
          value={port ?? ''}
          onChange={(e) => change({ port: e.target.value === '' ? null : Number(e.target.value) })}
          className="bg-bg-inset border border-border-soft px-2 min-h-[38px] min-w-[240px] max-w-[360px]"
        >
          <option value="">CHANNELS IN ORDER</option>
          {port !== null && !known && <option value={port}>{`OUTPUT PORT ${port + 1}`}</option>}
          {ports.map((p) => (
            <option key={p.id} value={p.id}>{`PATCH OF ${p.name.toUpperCase()} (${p.outputs})`}</option>
          ))}
        </select>
      </Row>
      {port === null ? (
        <Field label="INPUT 1 IS CONSOLE CHANNEL" value={String(first)} onDone={number((n) => change({ first: n }))} />
      ) : (
        <Field label="INPUT 1 IS OUTPUT NUMBER" value={String(firstOutput)} onDone={number((n) => change({ firstOutput: n }))} />
      )}
      {bad && <div role="alert" className="text-status-rec">Type a number from 1 to 512.</div>}
      <div className="text-text-secondary">
        {port === null
          ? 'Choose the port that is wired to the recorder, and it reads the patch of the console. Without a port, channels count up from the first one.'
          : 'The recorder reads the patch of this port and follows it when you change it. While you record, names stay.'}
      </div>
      {on && health.connected && patch.length > 0 && (
        <ul aria-label="PATCH" className="bg-bg-inset border border-border-soft p-2 grid grid-cols-2 gap-x-4 gap-y-1">
          {patch.map((l) => (
            <li key={`${l.input}-${l.track}`} className="flex justify-between gap-2">
              <span>{`IN ${l.input} · ${l.track}`}</span>
              <span className={l.channel === null ? 'text-text-secondary' : 'text-status-ok'}>{said(l)}</span>
            </li>
          ))}
        </ul>
      )}
    </Section>
  );
}
