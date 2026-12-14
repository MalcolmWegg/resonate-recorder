import { useSlateStore } from '../../stores/slateStore';

export function TakeStepper() {
  const { take, decTake, incTake, openKeypad } = useSlateStore();
  const formatted = `T${String(take).padStart(2, '0')}`;

  return (
    <div className="flex items-center gap-1 bg-bg-inset border border-border-hard p-1">
      <span className="font-mono text-[10px] font-bold text-text-muted px-1">TK</span>
      <button
        type="button"
        onClick={decTake}
        aria-label="Previous Take"
        className="hw-key min-w-[44px] min-h-[44px] text-sm font-mono"
      >
        −
      </button>
      <button
        type="button"
        onClick={() => openKeypad({ kind: 'slate_take' }, String(take))}
        aria-label="Edit Take"
        className="hw-key min-w-[60px] min-h-[44px] px-2 bg-bg-base text-lg font-mono font-bold text-text-primary tabular-nums"
        title="Tap to open numeric keypad"
      >
        {formatted}
      </button>
      <button
        type="button"
        onClick={incTake}
        aria-label="Next Take"
        className="hw-key min-w-[44px] min-h-[44px] text-sm font-mono text-border-active"
      >
        +
      </button>
    </div>
  );
}
