import { useState } from 'react';
import type { CuePoints } from '../../stores/takeCuesStore';
import { clearTakeCue, takeCue } from '../../stores/takeDeck';
import { formatDur } from './cueFiles';

const NUMBERS = [1, 2, 3, 4, 5, 6, 7, 8, 9];

/** Cue points 1-9 of a take, also on the number keys. */
export function TakeCueBar({ cues: points, disabled }: { cues?: CuePoints; disabled: boolean }) {
  const [clearing, setClearing] = useState(false);
  const press = (n: number) => {
    if (clearing) clearTakeCue(n);
    else takeCue(n);
    setClearing(false);
  };
  return (
    <div role="group" aria-label="Cue Points" className="flex items-stretch gap-1 bg-bg-panel border border-border-hard p-1.5 font-mono">
      {NUMBERS.map((n) => {
        const at = points?.[n];
        const isSet = at !== undefined;
        return (
          <button
            key={n}
            type="button"
            disabled={disabled || (clearing && !isSet)}
            onClick={() => press(n)}
            aria-label={isSet ? `${clearing ? 'Clear' : 'Play from'} cue ${n} at ${formatDur(at)}` : `Set cue ${n} here`}
            title={isSet ? `Play from ${formatDur(at)} (key ${n}). Shift + ${n} clears it` : `Set cue ${n} where the take is now (key ${n})`}
            className={`hw-key flex-1 min-w-0 min-h-[42px] px-1 text-xs ${isSet ? (clearing ? 'border-status-warn text-status-warn' : 'border-border-active text-text-primary') : 'text-text-muted'}`}
          >
            <span className="block font-bold">{n}</span>
            <span className="block text-[10px] tabular-nums">{isSet ? formatDur(at) : 'SET'}</span>
          </button>
        );
      })}
      <button
        type="button"
        aria-pressed={clearing}
        disabled={!points}
        onClick={() => setClearing((v) => !v)}
        className={`hw-key min-h-[42px] px-3 text-[10px] ${clearing ? 'border-status-warn text-status-warn' : 'text-text-secondary'}`}
      >
        {clearing ? 'WHICH ONE?' : 'CLEAR CUE'}
      </button>
    </div>
  );
}
