import { TimecodeDisplay } from '../hero/TimecodeDisplay';
import { QuickNotesInput } from './QuickNotesInput';
import { RollSelector } from './RollSelector';
import { SceneStepper } from './SceneStepper';
import { TakeStepper } from './TakeStepper';
import { TransportActions } from './TransportActions';

/** Q69: Bottom-center anchored Transport & Slate dock (closer to thumb/touchscreen on cart). */
export function SlateBar() {
  return (
    <section
      aria-label="Transport and Slate Deck"
      className="flex flex-wrap items-center justify-between gap-2 px-2 py-1.5 bg-bg-panel border-t border-border-hard"
    >
      <div className="flex flex-wrap items-center gap-2">
        <TransportActions />
        <TimecodeDisplay />
      </div>

      <div className="flex flex-col gap-1.5 flex-1 min-w-[360px]">
        <div className="flex flex-wrap items-center justify-end gap-2">
          <SceneStepper />
          <TakeStepper />
          <RollSelector />
        </div>
        <QuickNotesInput />
      </div>
    </section>
  );
}
