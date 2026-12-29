import { useState } from 'react';
import { useSavedLayouts } from '../../stores/savedLayouts';

const KEY = 'hw-key px-3 min-h-[44px] text-[11px] disabled:opacity-40';

/** Screens under a name: one touch and everything is where it was. Also while a take rolls. */
export function LayoutsKey() {
  const { list, save, recall, remove } = useSavedLayouts();
  const [open, setOpen] = useState(false);
  const [name, setName] = useState('');
  const known = list.some((l) => l.name === name.trim());

  return (
    <div className="relative flex-shrink-0">
      <button
        type="button"
        onClick={() => setOpen(!open)}
        aria-expanded={open}
        className={`hw-key px-2 py-0.5 text-[10px] font-mono ${open ? 'border-border-active text-border-active' : 'text-text-secondary'}`}
        title="Save how the screen looks, and bring it back: view, theme, sizes, meters, order, hidden and pinned tracks"
      >
        LAYOUTS
      </button>
      {open && (
        <div
          role="dialog"
          aria-label="Saved layouts"
          onKeyDown={(e) => e.key === 'Escape' && setOpen(false)}
          className="absolute bottom-full right-0 mb-1 z-50 w-[300px] max-h-[60vh] overflow-y-auto bg-bg-panel border border-border-active p-2 flex flex-col gap-1.5 text-[11px] shadow-xl"
        >
          {list.map((l) => (
            <div key={l.name} className="flex gap-1.5">
              <button
                type="button"
                aria-label={`Recall layout ${l.name}`}
                onClick={() => {
                  recall(l.name);
                  setOpen(false);
                }}
                className={`${KEY} flex-1 min-w-0 truncate text-left font-bold`}
              >
                {l.name}
              </button>
              <button type="button" aria-label={`Delete layout ${l.name}`} onClick={() => remove(l.name)} className={`${KEY} text-text-muted`}>
                ✕
              </button>
            </div>
          ))}
          <div className="flex gap-1.5">
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Name of this layout"
              aria-label="Layout name"
              className="flex-1 min-w-0 px-2 min-h-[44px] bg-bg-inset border border-border-soft"
            />
            <button
              type="button"
              disabled={!name.trim()}
              onClick={() => {
                save(name);
                setName('');
              }}
              className={KEY}
            >
              {known ? 'REPLACE' : 'SAVE'}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
