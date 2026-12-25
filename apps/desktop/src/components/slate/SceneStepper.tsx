import { useRolling } from '../../hooks/useRolling';
import { useSlateStore } from '../../stores/slateStore';

const KEY = 'hw-key min-w-[44px] min-h-[44px] font-mono disabled:opacity-60';

/** Q71: the scene opens the Slate Keypad, which takes the computer's keyboard as well. */
export function SceneStepper() {
  const { scene, stepPrev, stepLetter, stepNumber, openKeypad } = useSlateStore();
  const rolling = useRolling();

  return (
    <div className="flex items-center gap-1 bg-bg-inset border border-border-hard p-1">
      <span className="font-mono text-[10px] font-bold text-text-muted px-1">SCN</span>
      <button
        type="button"
        disabled={rolling}
        onClick={stepPrev}
        aria-label="Previous Scene"
        className={`${KEY} text-sm`}
        title="One step back (12B → 12A → 12 → 11, resets Take to 01)"
      >
        −
      </button>
      <button
        type="button"
        disabled={rolling}
        onClick={() => openKeypad({ kind: 'slate_scene' }, scene)}
        aria-label="Edit Scene"
        className="hw-key min-w-[68px] min-h-[44px] px-2 bg-bg-base text-lg font-mono font-bold text-text-primary tabular-nums"
        title="Click, then type the scene or tap it on the Slate Keypad"
      >
        {scene}
      </button>
      <button
        type="button"
        disabled={rolling}
        onClick={stepLetter}
        aria-label="Next Scene Letter"
        className={`${KEY} text-xs text-border-active`}
        title="Increment Scene Letter (12A → 12B, resets Take to 01)"
      >
        +A
      </button>
      <button
        type="button"
        disabled={rolling}
        onClick={stepNumber}
        aria-label="Next Scene Number"
        className={`${KEY} text-xs text-status-accent`}
        title="Increment Scene Number (12B → 13, resets Take to 01)"
      >
        +#
      </button>
    </div>
  );
}
