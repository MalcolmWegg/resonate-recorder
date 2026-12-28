import { useWidth } from '../../hooks/useWidth';
import { Guard } from '../common/Guard';
import { TimecodeDisplay } from '../hero/TimecodeDisplay';
import { QuickNotesInput } from './QuickNotesInput';
import { RollSelector } from './RollSelector';
import { SceneStepper } from './SceneStepper';
import { TakeStepper } from './TakeStepper';
import { TransportActions } from './TransportActions';

/**
 * Q69: Bottom-center anchored Transport & Slate dock (closer to thumb/touchscreen on cart).
 *
 * Deck >= 1400px wide — balanced 2-row hardware console grid (1120–1400: Notes on a 3rd row):
 *   ┌ Transport keys ─────────┐┌──────────────┐┌ Take notes ……………… [BANK] ┐
 *   └ SCN · TK · ROLL steppers ┘│  TIMECODE    │└ +quick chips ……………………… ┘
 *                               └──────────────┘
 * Deck <  1120px — the same four blocks wrap as a flex row.
 */
export function SlateBar() {
  // Layout follows the width actually available to the deck (tokens.css),
  // not the window width — the Sides drawer can take ~400 px and used to push Notes off-screen.
  const [ref, width] = useWidth<HTMLDivElement>();
  const size = width >= 1400 ? 'wide' : width >= 1120 ? 'middle' : 'narrow';
  return (
    <div ref={ref} data-size={size}>
      <section
        aria-label="Transport and Slate Deck"
        className="slate-deck flex flex-wrap items-center gap-x-3 gap-y-1.5 px-2 py-1.5 bg-bg-panel border-t border-border-hard"
      >
        <div className="slate-transport flex items-center">
          <Guard name="TRANSPORT KEYS" small>
            <TransportActions />
          </Guard>
        </div>

        <div className="slate-steppers flex flex-nowrap items-center gap-1.5" aria-label="Slate Steppers">
          <Guard name="SLATE" small>
            <SceneStepper />
            <TakeStepper />
            <RollSelector />
          </Guard>
        </div>

        <div className="slate-tc flex">
          <Guard name="TIMECODE" small>
            <TimecodeDisplay />
          </Guard>
        </div>

        <div className="slate-notes flex flex-1 min-w-[300px]">
          <Guard name="NOTES">
            <QuickNotesInput />
          </Guard>
        </div>
      </section>
    </div>
  );
}
