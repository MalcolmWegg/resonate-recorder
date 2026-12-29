import { useState } from 'react';
import { useSnapshotsStore, type NamedSnapshot } from '../../stores/snapshotsStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { ConfirmDialog } from '../common/ConfirmDialog';

const KEY = 'hw-key px-3 min-h-[42px] text-[11px] disabled:opacity-40';
const PARTS = [
  { part: 'names', label: 'NAMES AND ARM' },
  { part: 'inputs', label: 'INPUTS' },
  { part: 'sound', label: 'TRIM, FADERS, SENDS' },
] as const;
type Ask = { do: 'recall' | 'replace' | 'delete'; name: string };

/** The tracks as they were for Cast A, Cast B, the second unit. */
export function SnapshotsCard() {
  const { list, safe, undo, said, save, remove, setSafe, recall, undoRecall } = useSnapshotsStore();
  const tracks = useTracksStore((s) => s.tracks);
  const rolling = useTransportStore((s) => s.transport === 'recording');
  const [name, setName] = useState('');
  const [ask, setAsk] = useState<Ask | null>(null);
  const typed = name.trim();

  const store = () => {
    if (list.some((s) => s.name === typed)) setAsk({ do: 'replace', name: typed });
    else {
      void save(typed);
      setName('');
    }
  };
  const changes = (s: NamedSnapshot) => {
    const open = tracks.filter((t) => !t.ltcChannel && !t.slate && !safe.tracks.includes(t.index));
    const names = safe.names ? [] : open.filter((t) => s.cart.tracks[t.index]?.name && s.cart.tracks[t.index].name !== t.name);
    const inputs = safe.inputs ? [] : open.filter((t) => s.cart.tracks[t.index] && s.cart.tracks[t.index].inputSource !== t.inputSource);
    const kept = [...PARTS.filter((p) => safe[p.part]).map((p) => p.label), ...safe.tracks.map((i) => `track ${i + 1}`)];
    return [
      `${names.length} track names and ${inputs.length} inputs change.`,
      safe.sound ? '' : 'Trims, faders and sends go back to how they were saved.',
      kept.length ? `Recall Safe keeps ${kept.join(', ')}.` : '',
    ].filter(Boolean).join(' ');
  };
  const message = (a: Ask) => {
    const found = list.find((s) => s.name === a.name);
    if (a.do === 'recall') return found ? changes(found) : '';
    return a.do === 'replace' ? 'There is a snapshot with this name. It is replaced with the tracks as they are now.' : 'The snapshot is gone after this. The tracks stay as they are.';
  };
  const confirm = (a: Ask) => {
    setAsk(null);
    if (a.do === 'recall') void recall(a.name);
    else if (a.do === 'delete') remove(a.name);
    else {
      void save(a.name);
      setName('');
    }
  };

  return (
    <section aria-label="Snapshots" className="bg-bg-panel border border-border-hard p-3 flex flex-col gap-2.5 font-mono text-xs">
      <div className="font-bold text-border-active uppercase">SNAPSHOTS</div>
      <div className="text-text-secondary">
        Names, inputs, trims, faders and sends of all tracks. Scene, roll, timecode and outputs are not in it.
      </div>
      <div className="flex gap-2">
        <input
          type="text"
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder="Cast A"
          aria-label="Snapshot name"
          className="flex-1 min-w-0 px-2 bg-bg-inset border border-border-soft"
        />
        <button type="button" disabled={!typed} onClick={store} className={KEY}>
          SAVE SNAPSHOT
        </button>
      </div>
      {list.map((s) => (
        <div key={s.name} className="flex items-center gap-2 bg-bg-inset border border-border-soft px-2 py-1">
          <span className="flex-1 min-w-0">
            <span className="block truncate font-bold">{s.name}</span>
            <span className="block truncate text-[10px] text-text-muted">
              {s.cart.tracks.filter((t) => t.armed).map((t) => t.name).join(', ')}
            </span>
          </span>
          <button type="button" disabled={rolling} aria-label={`Recall ${s.name}`} onClick={() => setAsk({ do: 'recall', name: s.name })} className={`${KEY} border-border-active`}>
            RECALL
          </button>
          <button type="button" aria-label={`Delete ${s.name}`} onClick={() => setAsk({ do: 'delete', name: s.name })} className={`${KEY} text-text-secondary`}>
            DELETE
          </button>
        </div>
      ))}
      {rolling && <div className="text-status-warn">A snapshot cannot be recalled while recording.</div>}
      {said && (
        <div role="status" className={said.ok ? 'text-status-ok' : 'text-status-warn'}>{said.text}</div>
      )}
      {undo && (
        <button type="button" disabled={rolling} onClick={() => void undoRecall()} className={`${KEY} self-start`}>
          UNDO RECALL
        </button>
      )}

      <div className="font-bold text-border-active uppercase pt-1">RECALL SAFE</div>
      <div className="text-text-secondary">What is lit here stays as it is when a snapshot is recalled.</div>
      <div className="flex flex-wrap gap-1.5">
        {PARTS.map((p) => (
          <button key={p.part} type="button" aria-pressed={safe[p.part]} onClick={() => setSafe({ [p.part]: !safe[p.part] })} className={`${KEY} ${safe[p.part] ? 'border-status-warn text-status-warn' : ''}`}>
            {p.label}
          </button>
        ))}
      </div>
      <div role="group" aria-label="Safe tracks" className="flex flex-wrap gap-1">
        {tracks.filter((t) => !t.ltcChannel).map((t) => {
          const on = safe.tracks.includes(t.index);
          return (
            <button
              key={t.index}
              type="button"
              aria-pressed={on}
              aria-label={`Keep track ${t.index + 1}`}
              title={t.name}
              onClick={() => setSafe({ tracks: on ? safe.tracks.filter((i) => i !== t.index) : [...safe.tracks, t.index].sort((a, b) => a - b) })}
              className={`hw-key w-[72px] min-h-[42px] px-1 text-[10px] ${on ? 'border-status-warn text-status-warn' : 'text-text-secondary'}`}
            >
              <span className="block font-bold">{t.index + 1}</span>
              <span className="block truncate">{t.name}</span>
            </button>
          );
        })}
      </div>
      {ask && (
        <ConfirmDialog
          title={ask.do === 'recall' ? `Recall ${ask.name}?` : ask.do === 'replace' ? `Replace ${ask.name}?` : `Delete ${ask.name}?`}
          message={message(ask)}
          confirmLabel={ask.do === 'recall' ? 'RECALL' : ask.do === 'replace' ? 'REPLACE' : 'DELETE'}
          onConfirm={() => confirm(ask)}
          onCancel={() => setAsk(null)}
        />
      )}
    </section>
  );
}
