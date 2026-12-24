import { memo, useEffect, useMemo, useRef } from 'react';
import type { TranscriptSegmentItem } from '../../ipc/intelligenceTypes';

interface TranscriptWordsProps {
  segments: TranscriptSegmentItem[];
  playheadSec: number;
  playing: boolean;
  disabled: boolean;
  onJump: (sec: number) => void;
}

interface Piece {
  text: string;
  startSec: number;
}

/** Start a moment early, so the first sound of the word is heard too. */
export const LEAD_SEC = 0.15;

/** The last piece that has begun, or -1. */
export function pieceAt(pieces: Piece[], sec: number): number {
  let lo = 0;
  let hi = pieces.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (pieces[mid].startSec <= sec) lo = mid + 1;
    else hi = mid;
  }
  return lo - 1;
}

function clock(sec: number): string {
  const s = Math.floor(sec);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

const Word = memo(function Word({
  piece,
  active,
  disabled,
  onJump,
}: {
  piece: Piece;
  active: boolean;
  disabled: boolean;
  onJump: (sec: number) => void;
}) {
  const ref = useRef<HTMLButtonElement | null>(null);
  useEffect(() => {
    if (active) ref.current?.scrollIntoView?.({ block: 'nearest' });
  }, [active]);
  return (
    <button
      ref={ref}
      type="button"
      disabled={disabled}
      aria-current={active ? 'true' : undefined}
      onClick={() => onJump(Math.max(0, piece.startSec - LEAD_SEC))}
      title={`Play from ${clock(piece.startSec)}`}
      className={`px-[3px] py-0.5 text-left ${
        active ? 'bg-border-active text-text-inverse' : 'text-text-primary hover:bg-bg-raised'
      } ${disabled ? 'cursor-not-allowed' : 'cursor-pointer'}`}
    >
      {piece.text}
    </button>
  );
});

/** What was said in the take. A click on a word plays from there; the word being heard is lit. */
export function TranscriptWords({ segments, playheadSec, playing, disabled, onJump }: TranscriptWordsProps) {
  const lines = useMemo(() => {
    let first = 0;
    return segments.map((seg) => {
      // Older transcripts know the time of a whole phrase only, so that is what can be clicked.
      const pieces: Piece[] = seg.words?.length
        ? seg.words.map((w) => ({ text: w.text, startSec: w.startSec }))
        : [{ text: seg.text, startSec: seg.startSec }];
      const line = { startSec: seg.startSec, first, pieces };
      first += pieces.length;
      return line;
    });
  }, [segments]);
  const all = useMemo(() => lines.flatMap((l) => l.pieces), [lines]);
  const active = playing || playheadSec > 0 ? pieceAt(all, playheadSec + LEAD_SEC) : -1;

  return (
    <div aria-label="Take Transcript" className="flex flex-col gap-1 font-mono text-[15px] leading-6">
      {lines.map((l) => (
        <div key={l.first} className="flex gap-2">
          <span className="w-12 shrink-0 text-right text-[11px] text-text-muted tabular-nums">{clock(l.startSec)}</span>
          <div className="flex flex-wrap">
            {l.pieces.map((p, i) => (
              <Word key={i} piece={p} active={l.first + i === active} disabled={disabled} onJump={onJump} />
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}
