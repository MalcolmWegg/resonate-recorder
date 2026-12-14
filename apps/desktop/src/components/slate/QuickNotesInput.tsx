import { useState } from 'react';
import { useSlateStore } from '../../stores/slateStore';

export function QuickNotesInput() {
  const { notes, setNotes, noteBank, appendNotePhrase } = useSlateStore();
  const [bankOpen, setBankOpen] = useState(false);

  return (
    <div className="relative flex items-center gap-1.5 flex-1 min-w-[200px]">
      <input
        type="text"
        value={notes}
        onChange={(e) => setNotes(e.target.value)}
        placeholder="Take notes (Space safe while typing)..."
        aria-label="Take Notes"
        className="flex-1 min-h-[44px] px-2.5 bg-bg-inset border border-border-soft focus:border-border-active focus:outline-none text-sm text-text-primary placeholder:text-text-muted"
      />
      <button
        type="button"
        onClick={() => setBankOpen((v) => !v)}
        className={`hw-key min-h-[44px] px-2.5 text-[11px] font-mono ${
          bankOpen ? 'border-border-active text-border-active' : ''
        }`}
        title="1-Tap Note Bank phrases"
      >
        BANK
      </button>

      {bankOpen && (
        <div className="absolute right-0 top-[48px] z-40 w-[280px] bg-bg-panel border border-border-hard p-2 flex flex-wrap gap-1.5">
          {noteBank.map((phrase) => (
            <button
              key={phrase}
              type="button"
              onClick={() => {
                appendNotePhrase(phrase);
                setBankOpen(false);
              }}
              className="hw-key px-2 py-1.5 text-[11px] normal-case text-left"
            >
              + {phrase}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
