import { useSlateStore } from '../../stores/slateStore';

export function SceneStepper() {
  const { scene, stepPrev, stepLetter, stepNumber, openKeypad } = useSlateStore();

  return (
    <div className="flex items-center gap-1 bg-bg-inset border border-border-hard p-1">
      <span className="font-mono text-[10px] font-bold text-text-muted px-1">SCN</span>
      <button
        type="button"
        onClick={stepPrev}
        aria-label="Previous Scene"
        className="hw-key min-w-[44px] min-h-[44px] text-sm font-mono"
      >
        −
      </button>
      <button
        type="button"
        onClick={() => openKeypad({ kind: 'slate_scene' }, scene)}
        aria-label="Edit Scene"
        className="hw-key min-w-[68px] min-h-[44px] px-2 bg-bg-base text-lg font-mono font-bold text-text-primary tabular-nums"
        title="Tap to open touch Slate Keypad"
      >
        {scene}
      </button>
      <button
        type="button"
        onClick={stepLetter}
        aria-label="Next Scene Letter"
        className="hw-key min-w-[44px] min-h-[44px] text-xs font-mono text-border-active"
        title="Increment Scene Letter (12A → 12B, resets Take to 01)"
      >
        +A
      </button>
      <button
        type="button"
        onClick={stepNumber}
        aria-label="Next Scene Number"
        className="hw-key min-w-[44px] min-h-[44px] text-xs font-mono text-status-accent"
        title="Increment Scene Number (12B → 13, resets Take to 01)"
      >
        +#
      </button>
    </div>
  );
}
