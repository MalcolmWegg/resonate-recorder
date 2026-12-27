import { useEffect, useState } from 'react';

const ASK_MS = 3000;

/** Takes a song away with a second press, so that a slip of the finger does not. */
export function RemoveButton({ what, onRemove }: { what: string; onRemove: () => void }) {
  const [asked, setAsked] = useState(false);
  useEffect(() => {
    if (!asked) return undefined;
    const t = setTimeout(() => setAsked(false), ASK_MS);
    return () => clearTimeout(t);
  }, [asked]);
  return (
    <button
      type="button"
      aria-label={asked ? `Yes, remove ${what}` : `Remove ${what}`}
      onClick={() => (asked ? onRemove() : setAsked(true))}
      className={`hw-key shrink-0 min-w-[38px] min-h-[38px] px-2 font-mono text-[11px] ${
        asked ? 'border-status-rec text-status-rec font-bold' : 'text-text-muted'
      }`}
    >
      {asked ? 'REMOVE?' : '✕'}
    </button>
  );
}
