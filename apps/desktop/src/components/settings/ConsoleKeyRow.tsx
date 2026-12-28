import type { Bridges, ConsoleSettings } from '../../ipc/bridges';
import { Row } from './BridgeParts';

const LABEL = 'REC WITH THE SOFT KEY OF';
const GROUPS = [1, 2, 3, 4, 5, 6, 7, 8];

interface Props {
  state: Bridges;
  change: (part: Partial<ConsoleSettings>) => void;
}

/** A soft key of the console as REC, by way of a mute group nothing is in. */
export function ConsoleKeyRow({ state, change }: Props) {
  const { on, recGroup } = state.settings.console;
  const { health, keyReady, keyProblem } = state.status.console;
  return (
    <>
      <Row label={LABEL}>
        <select
          aria-label={LABEL}
          value={recGroup}
          onChange={(e) => change({ recGroup: Number(e.target.value) })}
          className="bg-bg-inset border border-border-soft px-2 min-h-[38px] min-w-[240px]"
        >
          <option value={0}>NO KEY</option>
          {GROUPS.map((g) => (
            <option key={g} value={g}>{`MUTE GROUP ${g}`}</option>
          ))}
        </select>
      </Row>
      {recGroup > 0 && (
        <div className="text-text-secondary">
          On the console, set a soft key to mute group {recGroup} and leave that group empty. One press rolls, two
          presses within a second stop. The key is lit while the recorder rolls. Make the group safe from scene
          recalls.
        </div>
      )}
      {on && health.connected && keyReady && <div className="text-status-ok font-bold">● REC KEY READY</div>}
      {on && health.connected && keyProblem && (
        <div role="alert" className="text-status-warn">
          {keyProblem}
        </div>
      )}
    </>
  );
}
