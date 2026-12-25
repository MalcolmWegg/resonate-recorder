import { useRolling } from '../../hooks/useRolling';
import { useSlateStore } from '../../stores/slateStore';

const KEY = 'hw-key min-w-[44px] min-h-[44px] text-sm font-mono disabled:opacity-60';

/** Q71: the number opens the numeric keypad, which takes the computer's keyboard as well. */
export function TakeStepper() {
  const { take, decTake, incTake, openKeypad } = useSlateStore();
  const rolling = useRolling();

  return (
    <div className="flex items-center gap-1 bg-bg-inset border border-border-hard p-1">
      <span className="font-mono text-[10px] font-bold text-text-muted px-1">TK</span>
      <button type="button" disabled={rolling} onClick={decTake} aria-label="Previous Take" className={KEY}>
        −
      </button>
      <button
        type="button"
        disabled={rolling}
        onClick={() => openKeypad({ kind: 'slate_take' }, String(take))}
        aria-label="Edit Take"
        className="hw-key min-w-[60px] min-h-[44px] px-2 bg-bg-base text-lg font-mono font-bold text-text-primary tabular-nums"
        title="Click, then type the number or tap it on the keypad"
      >
        {`T${String(take).padStart(2, '0')}`}
      </button>
      <button
        type="button"
        disabled={rolling}
        onClick={incTake}
        aria-label="Next Take"
        className={`${KEY} text-border-active`}
      >
        +
      </button>
    </div>
  );
}
