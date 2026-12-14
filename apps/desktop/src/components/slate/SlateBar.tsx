import { TimecodeDisplay } from '../hero/TimecodeDisplay';
import { QuickNotesInput } from './QuickNotesInput';
import { RollSelector } from './RollSelector';
import { SceneStepper } from './SceneStepper';
import { TakeStepper } from './TakeStepper';
import { TransportActions } from './TransportActions';

export function SlateBar() {
  return (
    <section
      aria-label="Transport and Slate Deck"
      className="flex flex-wrap items-center justify-between gap-2 px-2 py-2 bg-bg-panel border-b border-border-hard"
    >
      <div className="flex flex-wrap items-center gap-2">
        <TransportActions />
        <TimecodeDisplay />
      </div>

      <div className="flex flex-wrap items-center gap-2 flex-1 justify-end">
        <SceneStepper />
        <TakeStepper />
        <RollSelector />
        <QuickNotesInput />
      </div>
    </section>
  );
}
