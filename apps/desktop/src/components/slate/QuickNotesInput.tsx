import { useState } from 'react';
import { useSlateStore } from '../../stores/slateStore';
import { leaveOnEnter } from '../common/leaveField';

const QUICK_CHIPS = ['Plane', 'Genny', 'Rustle', 'Overlap', 'Great Alt'];

/** Two-row notes block: [Take notes input | BANK] over a row of 1-tap quick chips (Q73). */
export function QuickNotesInput() {
  const { notes, setNotes, noteBank, appendNotePhrase } = useSlateStore();
  const [bankOpen, setBankOpen] = useState(false);

  return (
    <div className="relative flex flex-col justify-center gap-1.5 flex-1 min-w-0">
      <div className="flex items-center gap-1.5 min-w-0">
        <input
          type="text"
          value={notes}
          onChange={(e) => setNotes(e.target.value)}
          onKeyDown={leaveOnEnter}
          placeholder="Take notes (Enter when done)..."
          aria-label="Take Notes"
          className="flex-1 min-w-0 min-h-[44px] px-2.5 bg-bg-inset border border-border-soft focus:border-border-active focus:outline-none text-xs text-text-primary placeholder:text-text-muted"
        />
        <button
          type="button"
          onClick={() => setBankOpen((v) => !v)}
          aria-expanded={bankOpen}
          className={`hw-key shrink-0 min-w-[64px] min-h-[44px] px-2.5 text-[11px] font-mono ${
            bankOpen ? 'border-border-active text-border-active' : 'text-text-secondary'
          }`}
          title="Full 1-Tap Note Bank phrases"
        >
          BANK
        </button>
      </div>

      {/* Q73: 1-tap preset chips directly under the Notes input */}
      <div
        className="flex flex-wrap items-center gap-1 min-w-0"
        aria-label="Quick Note Chips"
      >
        {QUICK_CHIPS.map((chip) => (
          <button
            key={chip}
            type="button"
            onClick={() => appendNotePhrase(chip)}
            className="hw-key shrink-0 min-h-[32px] px-2.5 text-[10px] font-mono normal-case whitespace-nowrap text-text-secondary hover:text-text-primary"
            title={`Append "${chip}" to take notes`}
          >
            +{chip}
          </button>
        ))}
      </div>

      {bankOpen && (
        <div className="absolute right-0 bottom-full mb-1 z-40 w-[280px] bg-bg-panel border border-border-hard p-2 flex flex-wrap gap-1.5">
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
