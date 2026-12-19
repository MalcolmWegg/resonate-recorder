import { useState } from 'react';
import type { PinnedCueItem, SidesDialogueBlock, SidesElementItem } from '../../ipc/intelligenceTypes';
import type { TrackInfo } from '../../ipc/types';

const TRACK_PALETTE = ['#00838F', '#2E7D32', '#E65100', '#1565C0', '#6A1B9A', '#AD1457'];

interface SidesElementViewProps {
  sceneNumber: string;
  element: SidesElementItem;
  isActive: boolean;
  isRecording: boolean;
  tracks: TrackInfo[];
  cues: PinnedCueItem[];
  latestSceneTakeId: string | null;
  latestSceneTakeLabel: string | null;
  onJumpToTake: (takeId: string, offsetSec: number) => void;
  onPlayTake: (takeId: string) => void;
  onPinCue: (sceneNumber: string, elementId: string, text: string) => void;
  onRemoveCue: (cueId: string) => void;
}

/**
 * Q90/Q91/Q92: Digital Script Page screenplay element.
 * Dialogue text is strictly passive (never triggers playback or arm/mute on click);
 * playback triggers strictly from explicit ▶ buttons.
 */
export function SidesElementView({
  sceneNumber,
  element,
  isActive,
  isRecording,
  tracks,
  cues,
  latestSceneTakeId,
  latestSceneTakeLabel,
  onJumpToTake,
  onPlayTake,
  onPinCue,
  onRemoveCue,
}: SidesElementViewProps) {
  const [addingCue, setAddingCue] = useState(false);
  const [cueDraft, setCueDraft] = useState('');

  const submitCue = () => {
    const trimmed = cueDraft.trim();
    if (!trimmed) return;
    onPinCue(sceneNumber, element.id, trimmed);
    setCueDraft('');
    setAddingCue(false);
  };

  const renderDialogueBlock = (block: SidesDialogueBlock, compact = false) => {
    const track = tracks.find((t) =>
      t.name.toUpperCase().includes(block.character.toUpperCase()),
    );
    const color = track ? TRACK_PALETTE[track.index % TRACK_PALETTE.length] : '#555555';
    const latestLink = block.takeLinks[block.takeLinks.length - 1] ?? null;
    const canPlayLast = Boolean(latestLink || latestSceneTakeId);

    const handlePlayLast = () => {
      if (latestLink) {
        onJumpToTake(latestLink.takeId, latestLink.offsetSec);
      } else if (latestSceneTakeId) {
        onPlayTake(latestSceneTakeId);
      }
    };

    return (
      <div
        className={`pl-2.5 pr-1 py-1 border-l-[3px] ${compact ? 'min-w-0' : 'mx-3'}`}
        style={{
          borderLeftColor: color,
          backgroundColor: isActive ? `${color}1F` : 'transparent',
        }}
      >
        <div className="flex items-center justify-between gap-1.5">
          <div className="flex items-center gap-1.5 flex-wrap">
            <span
              className="font-mono text-[0.9em] font-bold uppercase tracking-wider"
              style={{ color }}
            >
              {block.character}
            </span>
            {track && (
              <span className="font-mono text-[0.72em] px-1 py-0.5 bg-[#ECE8DD] text-[#333333] border border-[#C8C2B4]">
                CH {String(track.number).padStart(2, '0')}
              </span>
            )}
            {block.revised && (
              <span className="text-[0.8em] font-bold text-[#B86B00]" title="Overnight revision">
                *
              </span>
            )}
          </div>
          <button
            type="button"
            disabled={isRecording || !canPlayLast}
            onClick={handlePlayLast}
            className="px-1.5 py-0.5 text-[9px] font-mono font-bold border border-[#2E7D32] text-[#2E7D32] bg-white hover:bg-[#E8F5E9] disabled:opacity-40"
            title={
              latestLink
                ? `Play matched line in ${latestLink.takeLabel} @ ${latestLink.timecode}`
                : latestSceneTakeLabel
                  ? `Play latest scene take (${latestSceneTakeLabel}) from 0s`
                  : 'No recorded takes yet'
            }
          >
            ▶ LAST
          </button>
        </div>

        {block.parenthetical && (
          <div className="font-mono text-[0.82em] italic text-[#555555] pl-3">
            {block.parenthetical}
          </div>
        )}

        {/* Q91: Passive dialogue text — safe for pen markup & scrolling */}
        <div className="font-mono text-[0.95em] text-[#111111] leading-relaxed mt-0.5 select-text">
          {block.lines.map((line, i) => (
            <p key={i} className="m-0">
              {line}
            </p>
          ))}
        </div>

        {block.takeLinks.length > 0 && (
          <div className="flex flex-wrap items-center gap-1 mt-1">
            {block.takeLinks.map((link) => (
              <button
                key={`${link.takeId}-${link.offsetSec}`}
                type="button"
                disabled={isRecording}
                onClick={() => onJumpToTake(link.takeId, link.offsetSec)}
                className="px-1.5 py-0.5 text-[9px] font-mono font-bold border border-[#2E7D32] text-[#2E7D32] bg-white hover:bg-[#E8F5E9]"
                title={`Jump Take Review Playback to ${link.takeLabel} @ ${link.timecode}`}
              >
                ▶ {link.takeLabel} {link.timecode}
              </button>
            ))}
          </div>
        )}
      </div>
    );
  };

  return (
    <div
      className={`px-2 py-1.5 transition-colors ${
        isActive ? 'ring-1 ring-[#FF6D00]/60 bg-[#FFF8E1]' : ''
      }`}
    >
      {element.kind === 'action' && (
        <p className="font-mono text-[0.9em] text-[#222222] leading-relaxed m-0">
          {element.text}
          {element.revised && <span className="ml-1 text-[#B86B00] font-bold">*</span>}
        </p>
      )}

      {element.kind === 'dialogue' && element.block && renderDialogueBlock(element.block)}

      {element.kind === 'dual_dialogue' && (
        <div className="grid grid-cols-2 gap-2" aria-label="Dual Dialogue">
          {element.left && renderDialogueBlock(element.left, true)}
          {element.right && renderDialogueBlock(element.right, true)}
        </div>
      )}

      {cues.length > 0 && (
        <div className="flex flex-wrap gap-1 mt-1.5">
          {cues.map((cue) => (
            <span
              key={cue.id}
              className="inline-flex items-center gap-1 px-1.5 py-0.5 border border-[#B86B00] text-[#7A4400] bg-[#FFF3CD] font-mono text-[10px] font-bold"
            >
              <span>CUE: {cue.text}</span>
              <button
                type="button"
                onClick={() => onRemoveCue(cue.id)}
                aria-label={`Remove cue ${cue.text}`}
                className="text-[#7A4400] hover:text-black"
              >
                ×
              </button>
            </span>
          ))}
        </div>
      )}

      <div className="mt-1 flex items-center justify-end gap-1">
        {addingCue ? (
          <div className="flex items-center gap-1 w-full">
            <input
              type="text"
              value={cueDraft}
              onChange={(e) => setCueDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') submitCue();
                if (e.key === 'Escape') setAddingCue(false);
              }}
              placeholder="Pin Boom/Sound Cue..."
              aria-label="New Script Cue"
              className="flex-1 px-1.5 py-0.5 bg-white border border-[#B86B00] font-mono text-[10px] text-[#111111] focus:outline-none"
            />
            <button
              type="button"
              onClick={submitCue}
              aria-label="Pin Script Cue"
              className="px-1.5 py-0.5 text-[9px] font-mono font-bold border border-[#B86B00] bg-[#FFF3CD] text-[#7A4400]"
            >
              PIN
            </button>
          </div>
        ) : (
          <button
            type="button"
            onClick={() => setAddingCue(true)}
            className="text-[9px] font-mono text-[#666666] hover:text-[#B86B00]"
          >
            + CUE
          </button>
        )}
      </div>
    </div>
  );
}
