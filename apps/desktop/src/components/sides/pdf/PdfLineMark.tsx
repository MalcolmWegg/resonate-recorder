import { useState } from 'react';
import type { PinnedCueItem, SidesDialogueBlock, SidesElementItem } from '../../../ipc/intelligenceTypes';
import type { PdfPlace } from '../../../ipc/pdfPlaces';
import { channelPill, trackColor, trackForCharacter } from '../../../ipc/sidesTrackColor';
import type { TrackInfo } from '../../../ipc/types';

export interface LineActions {
  isRecording: boolean;
  onJumpToTake: (takeId: string, offsetSec: number) => void;
  onPinCue: (sceneNumber: string, elementId: string, text: string) => void;
  onRemoveCue: (cueId: string) => void;
}

interface Props extends LineActions {
  sceneNumber: string;
  element: SidesElementItem;
  place: PdfPlace;
  /** Cues and keys are shown at the first place of the line only. */
  first: boolean;
  page: { width: number; height: number };
  active: boolean;
  open: boolean;
  tracks: TrackInfo[];
  cues: PinnedCueItem[];
  onOpen: () => void;
}

const pct = (v: number, of: number) => `${(v / of) * 100}%`;
const KEY = 'px-1.5 min-h-[24px] text-[10px] font-mono font-bold border bg-white disabled:opacity-40';

/** What the recorder knows about one script line, laid over the line on the original page. */
export function PdfLineMark({ sceneNumber, element, place, first, page, active, open, tracks, cues, onOpen, isRecording, onJumpToTake, onPinCue, onRemoveCue }: Props) {
  const [draft, setDraft] = useState('');
  const block: SidesDialogueBlock | undefined = place.side === 'left' ? element.left : place.side === 'right' ? element.right : element.block;
  const track = block && trackForCharacter(block.character, tracks);
  const color = block ? trackColor(track) : '#8A8578';
  const pad = place.h > 0 ? 3 : 0;
  const links = block?.takeLinks ?? [];
  const pin = () => {
    if (!draft.trim()) return;
    onPinCue(sceneNumber, element.id, draft.trim());
    setDraft('');
  };
  return (
    <>
      <button
        type="button"
        aria-label={`Script line ${block?.character ?? 'action'}`}
        aria-pressed={open}
        data-element={element.id}
        data-active={active || undefined}
        onClick={onOpen}
        className="absolute p-0 bg-transparent cursor-pointer"
        style={{
          left: pct(place.x - pad - 3, page.width),
          top: pct(place.y - pad, page.height),
          width: pct(place.w + 2 * pad + 3, page.width),
          height: pct(place.h + 2 * pad, page.height),
          borderLeft: block ? `3px solid ${color}` : undefined,
          backgroundColor: active ? 'rgba(255, 176, 0, 0.38)' : 'transparent',
          outline: active ? '2px solid #FF6D00' : open ? '1px dashed #B86B00' : undefined,
          mixBlendMode: 'multiply',
        }}
      />
      {block && track && (
        <span
          className="absolute font-mono text-[9px] leading-none px-0.5 py-px bg-white border pointer-events-none -translate-x-full whitespace-nowrap"
          style={{ left: pct(place.x - pad - 5, page.width), top: pct(place.y, page.height), color, borderColor: color }}
        >
          {channelPill(track)}
        </span>
      )}
      {first && cues.length > 0 && (
        <div className="absolute flex flex-col items-end gap-0.5 pointer-events-none" style={{ right: 4, top: pct(place.y, page.height) }}>
          {cues.map((c) => (
            <span key={c.id} className="px-1 border border-[#B86B00] bg-[#FFF3CD] text-[#7A4400] font-mono text-[10px] font-bold">CUE: {c.text}</span>
          ))}
        </div>
      )}
      {first && open && (
        <div
          role="group"
          aria-label="Script line keys"
          className="absolute z-20 flex flex-wrap items-center gap-1 p-1 bg-[#FAF8F2] border border-[#B86B00] shadow-md max-w-[92%]"
          style={{ left: '4%', top: pct(place.y + place.h + 2 * pad, page.height) }}
        >
          {links.map((l) => (
            <button key={`${l.takeId}-${l.offsetSec}`} type="button" disabled={isRecording} onClick={() => onJumpToTake(l.takeId, l.offsetSec)} className={`${KEY} border-[#2E7D32] text-[#2E7D32]`} title={`Play this line in ${l.takeLabel}`}>
              ▶ {l.takeLabel} {l.timecode}
            </button>
          ))}
          {block && links.length === 0 && <span className="font-mono text-[10px] text-[#555555]">No take of this line yet</span>}
          {cues.map((c) => (
            <button key={c.id} type="button" onClick={() => onRemoveCue(c.id)} aria-label={`Remove cue ${c.text}`} className={`${KEY} border-[#B86B00] text-[#7A4400]`}>
              × {c.text}
            </button>
          ))}
          <input
            type="text"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'Enter') pin(); }}
            placeholder="Cue on this line..."
            aria-label="New Script Cue"
            className="min-h-[24px] w-32 px-1 bg-white border border-[#B86B00] font-mono text-[10px] text-[#111111]"
          />
          <button type="button" onClick={pin} aria-label="Pin Script Cue" className={`${KEY} border-[#B86B00] text-[#7A4400]`}>PIN</button>
        </div>
      )}
    </>
  );
}
