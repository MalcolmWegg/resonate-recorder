import { useState } from 'react';
import { applySnapshot, flushBackendSync } from '../../ipc/backendSync';
import { cmdSetTimecodeTrack, cmdSetTrackCount } from '../../ipc/commands';
import type { FullStateSnapshot } from '../../ipc/types';
import { useTracksStore } from '../../stores/tracksStore';
import { ConfirmDialog } from '../common/ConfirmDialog';

const COUNTS = [16, 32, 48, 64];
const TIMECODE_TRACK = 16;

/** How many tracks the cart has, and whether track 16 listens to timecode or records. */
export function TrackCountRow({ locked, onError }: { locked: boolean; onError: (msg: string | null) => void }) {
  const tracks = useTracksStore((s) => s.tracks);
  const [fewer, setFewer] = useState<number | null>(null);
  const count = tracks.length;
  const timecode = Boolean(tracks[TIMECODE_TRACK - 1]?.ltcChannel);

  const change = (call: () => Promise<FullStateSnapshot | null | undefined>) => {
    onError(null);
    // An arm or a solo pressed just before has to arrive first.
    void flushBackendSync()
      .then(call)
      .then((snap) => {
        if (snap) applySnapshot(snap);
      })
      .catch((err) => onError(`Tracks not changed: ${String(err)}`));
  };

  return (
    <div className="flex flex-wrap items-end gap-4 pt-2 border-t border-border-soft">
      <label className="flex flex-col gap-1">
        <span className="text-text-muted">TRACKS</span>
        <select
          disabled={locked}
          value={count}
          onChange={(e) => {
            const next = Number(e.target.value);
            if (next < count) setFewer(next);
            else change(() => cmdSetTrackCount(next));
          }}
          className="bg-bg-inset border border-border-hard px-2 py-1.5"
        >
          {COUNTS.map((n) => (
            <option key={n} value={n}>
              {n} tracks
            </option>
          ))}
        </select>
      </label>
      <label className="flex items-center gap-2 pb-1.5">
        <input
          type="checkbox"
          disabled={locked}
          checked={timecode}
          onChange={(e) => {
            const on = e.target.checked;
            change(() => cmdSetTimecodeTrack(on));
          }}
        />
        <span>Track {TIMECODE_TRACK} listens to LTC and is not recorded (off: it records like the others)</span>
      </label>
      {fewer !== null && (
        <ConfirmDialog
          title={`Only ${fewer} tracks`}
          message={`Tracks ${fewer + 1} to ${count} go away with their names and patch. Recorded takes stay as they are.`}
          confirmLabel={`KEEP ${fewer}`}
          onCancel={() => setFewer(null)}
          onConfirm={() => {
            const next = fewer;
            setFewer(null);
            change(() => cmdSetTrackCount(next));
          }}
        />
      )}
    </div>
  );
}
