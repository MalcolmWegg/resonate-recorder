import { useState } from 'react';
import type { PinnedCueItem, SidesDialogueBlock, SidesElementItem } from '../../ipc/intelligenceTypes';
import type { TrackInfo } from '../../ipc/types';

const TRACK_PALETTE = ['#00E5FF', '#00C853', '#FFB000', '#00B0FF', '#AA00FF', '#FF6D00'];

interface SidesElementViewProps {
  sceneNumber: string;
  element: SidesElementItem;
  tracks: TrackInfo[];
  cues: PinnedCueItem[];
  isActive: boolean;
  isRecording: boolean;
  latestSceneTakeId?: string | null;
  latestSceneTakeLabel?: string | null;
  onPinCue: (sceneNumber: string, elementId: string, text: string) => void;
  onRemoveCue: (cueId: string) => void;
  onJumpToTake: (takeId: string, offsetSec: number) => void;
}

function findTrackForCharacter(character: string, tracks: TrackInfo[]): TrackInfo | undefined {
  const key = character.trim().toUpperCase();
  if (!key) return undefined;
  return tracks.find((t) => t.name.toUpperCase().includes(key));
}

function colorForTrack(track?: TrackInfo): string {
  if (!track) return '#666666';
  return TRACK_PALETTE[track.index % TRACK_PALETTE.length];
}

export function SidesElementView({
  sceneNumber,
  element,
  tracks,
  cues,
  isActive,
  isRecording,
  latestSceneTakeId,
  latestSceneTakeLabel,
  onPinCue,
  onRemoveCue,
  onJumpToTake,
}: SidesElementViewProps) {
  const [addingCue, setAddingCue] = useState(false);
  const [cueDraft, setCueDraft] = useState('');

  const submitCue = () => {
    if (!cueDraft.trim()) return;
    onPinCue(sceneNumber, element.id, cueDraft.trim());
    setCueDraft('');
    setAddingCue(false);
  };

  const renderDialogueBlock = (block: SidesDialogueBlock, compact = false) => {
    const mapped = findTrackForCharacter(block.character, tracks);
    const color = colorForTrack(mapped);
    const latestLink = block.takeLinks[0] ?? null;
    const canPlayLast = Boolean(latestLink || latestSceneTakeId);

    const handlePlayLast = () => {
      if (latestLink) {
        onJumpToTake(latestLink.takeId, latestLink.offsetSec);
      } else if (latestSceneTakeId) {
        onJumpToTake(latestSceneTakeId, 0);
      }
    };

    return (
      <div
        className={`border-l-2 pl-2 py-1 ${compact ? 'bg-bg-inset px-1.5' : ''}`}
        style={{ borderColor: color }}
      >
        <div className="flex flex-wrap items-center justify-between gap-1 font-mono text-[11px]">
          <div className="flex flex-wrap items-center gap-1.5">
            {/* Safety Rule (SIDES_INTEGRATION §3): Character badge is strictly read-only, never arms/mutes */}
            <span className="font-bold uppercase tracking-wide" style={{ color }}>
              {block.character}
            </span>
            {mapped && (
              <span
                className="px-1 py-0.5 text-[9px] font-bold border bg-bg-panel"
                style={{ borderColor: color, color }}
              >
                [CH {String(mapped.number).padStart(2, '0')}]
              </span>
            )}
            {block.revised && (
              <span className="text-[10px] font-bold text-status-warn" title="Overnight revision">
                *
              </span>
            )}
          </div>
          <button
            type="button"
            disabled={isRecording || !canPlayLast}
            onClick={handlePlayLast}
            className="hw-key px-1.5 py-0.5 text-[9px] font-mono border-status-ok text-status-ok disabled:opacity-40"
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
          <div className="font-mono text-[10px] italic text-text-muted">{block.parenthetical}</div>
        )}
        <div className="font-mono text-xs text-text-primary leading-snug mt-0.5">
          {block.lines.map((line, i) => (
            <p key={i}>{line}</p>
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
                className="hw-key px-1.5 py-0.5 text-[9px] font-mono border-status-ok text-status-ok"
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
      className={`p-1.5 border ${
        isActive ? 'border-status-accent bg-bg-raised' : 'border-border-soft bg-bg-panel'
      }`}
    >
      {element.kind === 'action' && (
        <p className="font-mono text-[11px] text-text-secondary leading-snug">
          {element.text}
          {element.revised && <span className="ml-1 text-status-warn font-bold">*</span>}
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
              className="inline-flex items-center gap-1 px-1.5 py-0.5 border border-status-warn text-status-warn bg-bg-inset font-mono text-[10px]"
            >
              <span>CUE: {cue.text}</span>
              <button
                type="button"
                onClick={() => onRemoveCue(cue.id)}
                aria-label={`Remove cue ${cue.text}`}
                className="text-text-muted hover:text-text-primary"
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
              className="flex-1 px-1.5 py-0.5 bg-bg-inset border border-status-warn font-mono text-[10px] text-text-primary focus:outline-none"
            />
            <button
              type="button"
              onClick={submitCue}
              aria-label="Pin Script Cue"
              className="hw-key px-1.5 py-0.5 text-[9px] font-mono border-status-warn text-status-warn"
            >
              PIN
            </button>
          </div>
        ) : (
          <button
            type="button"
            onClick={() => setAddingCue(true)}
            className="text-[9px] font-mono text-text-muted hover:text-status-warn"
          >
            + CUE
          </button>
        )}
      </div>
    </div>
  );
}
