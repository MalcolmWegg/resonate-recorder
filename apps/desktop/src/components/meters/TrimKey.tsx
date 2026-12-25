import { useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useEscape } from '../../hooks/useEscape';
import type { TrackInfo } from '../../ipc/types';
import { useTracksStore } from '../../stores/tracksStore';

const shown = (db: number) => `${db >= 0 ? '+' : ''}${db}dB`;
const BIG = 'hw-key min-w-[64px] min-h-[52px] text-base font-mono';

/**
 * Trim of a track, -24 to +24 dB. With the mouse: click +1, Alt -1, Shift back to 0. A finger
 * has no Alt key: a tap opens keys for up, down and 0 dB.
 */
export function TrimKey({ track, size }: { track: TrackInfo; size: string }) {
  const setTrackGain = useTracksStore((s) => s.setTrackGain);
  const [open, setOpen] = useState(false);
  const touched = useRef(false);
  useEscape(open, () => setOpen(false));
  const step = (db: number) => setTrackGain(track.index, track.gainDb + db);

  return (
    <>
      <button
        type="button"
        disabled={track.ltcChannel}
        onPointerDown={(e) => {
          touched.current = e.pointerType === 'touch' || e.pointerType === 'pen';
        }}
        onClick={(e) => {
          if (touched.current) setOpen(true);
          else if (e.shiftKey) setTrackGain(track.index, 0);
          else step(e.altKey ? -1 : 1);
          touched.current = false;
        }}
        aria-label={`Trim Gain Track ${track.number}`}
        className={`hw-key ${size} font-mono tabular-nums px-1 ${
          track.gainDb !== 0 ? 'border-border-active text-text-primary' : 'text-text-secondary'
        }`}
        title="Trim (-24..+24 dB): click +1 dB, Alt+click -1 dB, Shift+click 0 dB. On a touch screen: tap"
      >
        {shown(track.gainDb)}
      </button>
      {open &&
        createPortal(
          <div
            role="dialog"
            aria-label={`Trim of Track ${track.number}`}
            onClick={() => setOpen(false)}
            className="fixed inset-0 z-50 bg-black/60 flex items-center justify-center p-4"
          >
            <div
              onClick={(e) => e.stopPropagation()}
              className="bg-bg-panel border border-border-active p-3 flex flex-col gap-3 font-mono"
            >
              <div className="flex items-center justify-between gap-6 text-xs">
                <span className="font-bold uppercase">TRIM {track.name}</span>
                <span className="text-lg font-bold tabular-nums">{shown(track.gainDb)}</span>
              </div>
              <div className="flex gap-2">
                <button type="button" aria-label="Trim down" onClick={() => step(-1)} className={BIG}>
                  −1
                </button>
                <button type="button" aria-label="Trim up" onClick={() => step(1)} className={BIG}>
                  +1
                </button>
                <button type="button" onClick={() => setTrackGain(track.index, 0)} className={BIG}>
                  0 dB
                </button>
                <button type="button" onClick={() => setOpen(false)} className={BIG}>
                  DONE
                </button>
              </div>
            </div>
          </div>,
          document.body,
        )}
    </>
  );
}
