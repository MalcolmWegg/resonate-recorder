import { useState } from 'react';
import { useSlateStore } from '../../stores/slateStore';

/** Q71: Single-click opens touch Slate Keypad; double-click switches to direct inline typing. */
export function SceneStepper() {
  const { scene, setScene, stepPrev, stepLetter, stepNumber, openKeypad } = useSlateStore();
  const [inline, setInline] = useState(false);
  const [draft, setDraft] = useState(scene);

  const commit = () => {
    const trimmed = draft.trim().toUpperCase();
    if (trimmed) setScene(trimmed);
    setInline(false);
  };

  return (
    <div className="flex items-center gap-1 bg-bg-inset border border-border-hard p-1">
      <span className="font-mono text-[10px] font-bold text-text-muted px-1">SCN</span>
      <button type="button" onClick={stepPrev} aria-label="Previous Scene" className="hw-key min-w-[44px] min-h-[44px] text-sm font-mono">
        −
      </button>
      {inline ? (
        <input
          type="text"
          autoFocus
          value={draft}
          aria-label="Inline Scene Input"
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === 'Enter') commit();
            if (e.key === 'Escape') setInline(false);
          }}
          className="w-[72px] min-h-[44px] px-2 bg-bg-base border border-border-active text-lg font-mono font-bold text-text-primary text-center uppercase focus:outline-none"
        />
      ) : (
        <button
          type="button"
          onClick={() => openKeypad({ kind: 'slate_scene' }, scene)}
          onDoubleClick={() => {
            setDraft(scene);
            setInline(true);
          }}
          aria-label="Edit Scene"
          className="hw-key min-w-[68px] min-h-[44px] px-2 bg-bg-base text-lg font-mono font-bold text-text-primary tabular-nums"
          title="Click for touch Slate Keypad • Double-click to type inline"
        >
          {scene}
        </button>
      )}
      <button type="button" onClick={stepLetter} aria-label="Next Scene Letter" className="hw-key min-w-[44px] min-h-[44px] text-xs font-mono text-border-active" title="Increment Scene Letter (12A → 12B, resets Take to 01)">
        +A
      </button>
      <button type="button" onClick={stepNumber} aria-label="Next Scene Number" className="hw-key min-w-[44px] min-h-[44px] text-xs font-mono text-status-accent" title="Increment Scene Number (12B → 13, resets Take to 01)">
        +#
      </button>
    </div>
  );
}
