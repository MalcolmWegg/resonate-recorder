import type { TranscriptHitItem } from '../../ipc/intelligenceTypes';
import { useTakesStore } from '../../stores/takesStore';
import { useTransportStore } from '../../stores/transportStore';

interface TranscriptSearchResultsProps {
  query: string;
  hits: TranscriptHitItem[];
}

/**
 * Offline Whisper Take Intelligence full-text search results (`SIGNATURE_FEATURES.md` §1, Q55).
 * Clicking any hit jumps Take Review Playback directly to that take & timecode.
 */
export function TranscriptSearchResults({ query, hits }: TranscriptSearchResultsProps) {
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const jumpToTakeAtOffset = useTakesStore((s) => s.jumpToTakeAtOffset);

  if (!query.trim() || hits.length === 0) {
    return null;
  }

  return (
    <div
      aria-label="Transcript Search Hits"
      className="px-2 py-1 bg-bg-inset border-b border-border-hard flex flex-col gap-1 max-h-[82px] overflow-y-auto"
    >
      <div className="font-mono text-[10px] font-bold uppercase text-status-accent">
        TRANSCRIPT MATCHES ({hits.length}) — CLICK TO JUMP PLAYBACK
      </div>
      <div className="flex flex-wrap gap-1.5">
        {hits.map((hit) => (
          <button
            key={`${hit.takeId}-${hit.startSec}`}
            type="button"
            disabled={isRecording}
            onClick={() => jumpToTakeAtOffset(hit.takeId, hit.startSec, isRecording)}
            className="hw-key px-2 py-0.5 text-left text-[10px] font-mono border-status-accent text-text-primary"
            title={`Jump to ${hit.scene}_T${String(hit.take).padStart(2, '0')} @ ${hit.timecode}`}
          >
            <span className="text-status-accent font-bold">
              {hit.scene}_T{String(hit.take).padStart(2, '0')} {hit.timecode}
            </span>{' '}
            <span className="text-text-secondary">“{hit.snippet}”</span>
          </button>
        ))}
      </div>
    </div>
  );
}
