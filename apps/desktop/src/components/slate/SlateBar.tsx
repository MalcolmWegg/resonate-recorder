import { TimecodeDisplay } from '../hero/TimecodeDisplay';
import { QuickNotesInput } from './QuickNotesInput';
import { RollSelector } from './RollSelector';
import { SceneStepper } from './SceneStepper';
import { TakeStepper } from './TakeStepper';
import { TransportActions } from './TransportActions';

/**
 * Q69: Bottom-center anchored Transport & Slate dock (closer to thumb/touchscreen on cart).
 *
 * >= 1280px — balanced 2-row hardware console grid:
 *   ┌ Transport keys ─────────┐┌──────────────┐┌ Take notes ……………… [BANK] ┐
 *   └ SCN · TK · ROLL steppers ┘│  TIMECODE    │└ +quick chips ……………………… ┘
 *                               └──────────────┘
 * <  1280px — the same four blocks wrap as a flex row.
 */
export function SlateBar() {
  return (
    <section
      aria-label="Transport and Slate Deck"
      className="flex flex-wrap items-center gap-x-3 gap-y-1.5 px-2 py-1.5 bg-bg-panel border-t border-border-hard xl:grid xl:grid-cols-[auto_auto_minmax(300px,1fr)] xl:grid-rows-[auto_auto] xl:items-stretch"
    >
      <div className="flex items-center xl:col-start-1 xl:row-start-1">
        <TransportActions />
      </div>

      <div
        className="flex flex-nowrap items-center gap-1.5 xl:col-start-1 xl:row-start-2"
        aria-label="Slate Steppers"
      >
        <SceneStepper />
        <TakeStepper />
        <RollSelector />
      </div>

      <div className="flex xl:col-start-2 xl:row-start-1 xl:row-span-2">
        <TimecodeDisplay />
      </div>

      <div className="flex flex-1 min-w-[300px] xl:min-w-0 xl:col-start-3 xl:row-start-1 xl:row-span-2">
        <QuickNotesInput />
      </div>
    </section>
  );
}
