import { useEffect } from 'react';
import { useOutputMatrixStore, type TalkKeyId } from '../../stores/outputMatrixStore';
import { dropHeldTalk, pressTalk, releaseTalk } from '../../stores/talkPress';

const KEYS = {
  slate: {
    label: 'SLATE',
    title:
      'Q62: your mic to Mix L/R, both IFBs and the dimmed headphones (a tone while no talkback mic is chosen). Tap = stays on, hold = talk while held. F8',
    on: 'bg-status-accent text-text-inverse border-status-accent',
  },
  private_line: {
    label: 'PL IFB',
    title:
      'Q62: your mic to IFB 2 (Boom Op) alone. Never recorded, never in the mix. Tap = stays on, hold = talk while held. F7',
    on: 'bg-status-info text-text-inverse border-status-info',
  },
} as const;

/** SLATE or PRIVATE LINE: tap to latch, hold to talk. */
export function TalkKey({ talk, className = '' }: { talk: TalkKeyId; className?: string }) {
  const open = useOutputMatrixStore((s) =>
    talk === 'slate' ? s.matrix.slateActive : s.matrix.privateLineActive,
  );
  const key = KEYS[talk];
  // The key can leave the screen while it is held (another view): its release never comes.
  useEffect(() => dropHeldTalk, []);
  return (
    <button
      type="button"
      aria-pressed={open}
      title={key.title}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        // Keep the release even if the finger slides off the key.
        e.currentTarget.setPointerCapture?.(e.pointerId);
        pressTalk(talk);
      }}
      onPointerUp={() => releaseTalk(talk)}
      onPointerCancel={dropHeldTalk}
      onContextMenu={(e) => e.preventDefault() /* a long touch is push-to-talk, not a right-click */}
      onClick={(e) => {
        // A click without a pointer comes from the keyboard or a screen reader.
        if (e.detail === 0) {
          pressTalk(talk);
          releaseTalk(talk);
        }
      }}
      className={`hw-key min-h-[44px] px-3 text-[11px] font-mono font-bold touch-none ${
        open ? key.on : 'text-text-secondary'
      } ${className}`}
    >
      {open ? `${key.label} ON` : key.label}
    </button>
  );
}
