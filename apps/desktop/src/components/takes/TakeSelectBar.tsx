import { useState } from 'react';
import type { TakeEntry } from '../../ipc/types';
import { useTakeSelection } from '../../stores/takeSelectionStore';
import { BatchEditModal } from './BatchEditModal';

const KEY = 'hw-key px-2 min-h-[28px] text-[10px] font-mono';

/** Choose takes in the list and change them together. Only takes that show can be changed. */
export function TakeSelectBar({ shown }: { shown: TakeEntry[] }) {
  const { selecting, chosen, start, stop, chooseAll } = useTakeSelection();
  const [editing, setEditing] = useState<TakeEntry[] | null>(null);
  if (!selecting) {
    return (
      <button
        type="button"
        onClick={() => start()}
        disabled={shown.length === 0}
        title="Choose several takes and change them together. Ctrl+click on a take does the same."
        className={`${KEY} text-text-secondary`}
      >
        SELECT
      </button>
    );
  }
  const takes = shown.filter((t) => chosen.has(t.id));
  const all = takes.length === shown.length;
  return (
    <div className="flex items-center gap-1" role="group" aria-label="Chosen Takes">
      <button
        type="button"
        onClick={() => setEditing(takes)}
        disabled={takes.length === 0}
        className={`${KEY} ${takes.length ? 'border-border-active text-border-active font-bold' : 'text-text-muted'}`}
      >
        EDIT {takes.length} TAKE{takes.length === 1 ? '' : 'S'}
      </button>
      <button
        type="button"
        onClick={() => chooseAll(all ? [] : shown.map((t) => t.id))}
        className={`${KEY} text-text-secondary`}
      >
        {all ? 'NONE' : 'ALL SHOWN'}
      </button>
      <button type="button" onClick={stop} className={`${KEY} text-text-secondary`}>
        END SELECT
      </button>
      {editing && (
        <BatchEditModal
          takes={editing}
          onCancel={() => setEditing(null)}
          onDone={() => {
            setEditing(null);
            stop();
          }}
        />
      )}
    </div>
  );
}
