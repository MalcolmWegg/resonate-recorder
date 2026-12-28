import type { Bridges, ConsoleKeyKind, ConsoleSettings } from '../../ipc/bridges';
import { Row, Section, Switch } from './BridgeParts';

const GROUPS = [1, 2, 3, 4, 5, 6, 7, 8];
const TALK = 'TALKBACK KEY OPENS THE SLATE MIC';
type GroupField = 'recGroup' | 'circleGroup' | 'falseGroup' | 'wildGroup';
const KEYS: Array<{ key: ConsoleKeyKind; field: GroupField; name: string; does: string }> = [
  { key: 'rec', field: 'recGroup', name: 'REC', does: 'One press rolls, two within a second stop. Lit while it rolls.' },
  { key: 'circle', field: 'circleGroup', name: 'CIRCLE', does: 'Circles the last take. Press again to undo. Lit when it is circled.' },
  { key: 'falseTake', field: 'falseGroup', name: 'FALSE TAKE', does: 'Marks the last take. While it rolls, two presses stop it and mark it.' },
  { key: 'wild', field: 'wildGroup', name: 'WILD', does: 'The next take is a wild track. Lit while it is on.' },
];

interface Props {
  state: Bridges;
  change: (part: Partial<ConsoleSettings>) => void;
}

/** Soft keys of the console as keys of the recorder, by way of mute groups nothing is in. */
export function ConsoleKeys({ state, change }: Props) {
  const settings = state.settings.console;
  const { health, keys } = state.status.console;
  const connected = settings.on && health.connected;
  const taken = KEYS.map((k) => settings[k.field]).filter((g) => g > 0);
  return (
    <Section title="SOFT KEYS ON THE CONSOLE">
      <div className="text-text-secondary">
        On the console, set a soft key to a mute group and leave that group empty. Choose the same group here. Make
        these groups safe from scene recalls.
      </div>
      {KEYS.map(({ key, field, name, does }) => {
        const group = settings[field];
        const shown = connected && group > 0 ? keys.find((k) => k.key === key) : undefined;
        return (
          <div key={key} className="flex flex-col gap-1">
            <Row label={`${name} IS THE KEY OF`}>
              <select
                aria-label={`${name} IS THE KEY OF`}
                value={group}
                onChange={(e) => change({ [field]: Number(e.target.value) })}
                className="bg-bg-inset border border-border-soft px-2 min-h-[38px] min-w-[240px]"
              >
                <option value={0}>NO KEY</option>
                {GROUPS.map((g) => (
                  <option key={g} value={g} disabled={g !== group && taken.includes(g)}>
                    {`MUTE GROUP ${g}`}
                  </option>
                ))}
              </select>
            </Row>
            {group > 0 && <div className="text-text-secondary">{does}</div>}
            {shown && !shown.problem && <div className="text-status-ok font-bold">{`● ${name} KEY READY`}</div>}
            {shown?.problem && (
              <div role="alert" className="text-status-warn">
                {shown.problem}
              </div>
            )}
          </div>
        );
      })}
      <Row label={TALK}>
        <Switch label={TALK} on={settings.talkSlate} onChange={(talkSlate) => change({ talkSlate })} />
      </Row>
      {settings.talkSlate && (
        <div className="text-text-secondary">
          While you talk on the console, SLATE is held here. The recorder uses its own talkback mic, chosen
          under Outputs.
        </div>
      )}
    </Section>
  );
}
