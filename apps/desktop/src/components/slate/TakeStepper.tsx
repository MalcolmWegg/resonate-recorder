import { useState } from 'react';
import { useSlateStore } from '../../stores/slateStore';

/** Q71: Single-click opens numeric keypad; double-click switches to direct inline typing. */
export function TakeStepper() {
  const { take, setTake, decTake, incTake, openKeypad } = useSlateStore();
  const [inline, setInline] = useState(false);
  const [draft, setDraft] = useState(String(take));
  const formatted = `T${String(take).padStart(2, '0')}`;

  const commit = () => {
    const num = Number.parseInt(draft, 10);
    if (!Number.isNaN(num) && num >= 1) setTake(num);
    setInline(false);
  };

  return (
    <div className="flex items-center gap-1 bg-bg-inset border border-border-hard p-1">
      <span className="font-mono text-[10px] font-bold text-text-muted px-1">TK</span>
      <button type="button" onClick={decTake} aria-label="Previous Take" className="hw-key min-w-[44px] min-h-[44px] text-sm font-mono">
        −
      </button>
      {inline ? (
        <input
          type="number"
          min={1}
          autoFocus
          value={draft}
          aria-label="Inline Take Input"
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === 'Enter') commit();
            if (e.key === 'Escape') setInline(false);
          }}
          className="w-[64px] min-h-[44px] px-2 bg-bg-base border border-border-active text-lg font-mono font-bold text-text-primary text-center tabular-nums focus:outline-none"
        />
      ) : (
        <button
          type="button"
          onClick={() => openKeypad({ kind: 'slate_take' }, String(take))}
          onDoubleClick={() => {
            setDraft(String(take));
            setInline(true);
          }}
          aria-label="Edit Take"
          className="hw-key min-w-[60px] min-h-[44px] px-2 bg-bg-base text-lg font-mono font-bold text-text-primary tabular-nums"
          title="Click for touch numeric keypad • Double-click to type inline"
        >
          {formatted}
        </button>
      )}
      <button type="button" onClick={incTake} aria-label="Next Take" className="hw-key min-w-[44px] min-h-[44px] text-sm font-mono text-border-active">
        +
      </button>
    </div>
  );
}
