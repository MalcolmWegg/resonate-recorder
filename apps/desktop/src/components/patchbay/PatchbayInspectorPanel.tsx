import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { CanvasMeter } from '../meters/CanvasMeter';

interface PatchbayInspectorPanelProps {
  bankLabel: string;
  inputCols: number[];
  selectedTrackIdx: number;
}

/** Right-side Live Input Meter Bank & Selected Track Inspector inside Crosspoint I/O Matrix. */
export function PatchbayInspectorPanel({
  bankLabel,
  inputCols,
  selectedTrackIdx,
}: PatchbayInspectorPanelProps) {
  const { tracks, setTrackName, setTrackGain, cycleTrackHpf, toggleTrackPhase, toggleArm } =
    useTracksStore();
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const track = tracks[selectedTrackIdx] ?? tracks[0];

  return (
    <aside
      aria-label="Patchbay Live Input Inspector"
      className="bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-3 min-w-[320px] overflow-y-auto font-mono text-xs"
    >
      {track && (
        <div className="bg-bg-inset border border-border-soft p-2.5 flex flex-col gap-2">
          <div className="flex items-center justify-between">
            <span className="text-border-active font-bold uppercase">
              TRACK {String(track.number).padStart(2, '0')} INSPECTOR
            </span>
            <span className="text-[10px] text-text-muted">
              {track.inputSource < 0
                ? 'UNPATCHED (NO INPUT)'
                : `${track.slate ? 'SLATE ONLY' : 'PATCHED'} ← HW IN ${String(track.inputSource + 1).padStart(2, '0')}`}
            </span>
          </div>
          <input
            type="text"
            value={track.name}
            onChange={(e) => setTrackName(track.index, e.target.value)}
            aria-label="Inspector Track Name"
            className="bg-bg-base border border-border-soft px-2 py-1 text-sm font-bold text-text-primary focus:border-border-active focus:outline-none"
          />
          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              disabled={isRecording || track.ltcChannel}
              onClick={() => toggleArm(track.index, isRecording)}
              className={`hw-key px-2.5 py-1 text-[10px] ${
                track.armed ? 'bg-status-rec text-white border-status-rec' : 'text-text-muted'
              }`}
            >
              {track.armed ? 'ARMED' : 'DISARMED'}
            </button>
            <button
              type="button"
              disabled={track.ltcChannel}
              onClick={() => cycleTrackHpf(track.index)}
              className={`hw-key px-2 py-1 text-[10px] ${
                (track.hpfHz ?? 0) > 0 ? 'border-border-active text-border-active' : 'text-text-muted'
              }`}
            >
              HPF: {(track.hpfHz ?? 0) > 0 ? `${track.hpfHz}Hz` : 'OFF'}
            </button>
            <button
              type="button"
              disabled={track.ltcChannel}
              onClick={() => toggleTrackPhase(track.index)}
              className={`hw-key px-2 py-1 text-[10px] ${
                track.phaseInvert ? 'border-status-warn text-status-warn' : 'text-text-muted'
              }`}
            >
              PHASE Ø
            </button>
            <button
              type="button"
              disabled={track.ltcChannel}
              onClick={() => setTrackGain(track.index, track.gainDb - 1)}
              className="hw-key px-2 py-1 text-[10px]"
            >
              −1dB
            </button>
            <span className="px-1.5 text-[11px] font-bold tabular-nums">
              {track.gainDb >= 0 ? `+${track.gainDb}` : track.gainDb}dB
            </span>
            <button
              type="button"
              disabled={track.ltcChannel}
              onClick={() => setTrackGain(track.index, track.gainDb + 1)}
              className="hw-key px-2 py-1 text-[10px]"
            >
              +1dB
            </button>
          </div>
        </div>
      )}

      <div className="flex flex-col gap-1 flex-1 min-h-0">
        <div className="text-[10px] font-bold text-text-muted uppercase">
          LIVE HARDWARE INPUT METERS (IN {bankLabel})
        </div>
        <div className="flex flex-col gap-1 overflow-y-auto pr-1">
          {inputCols.map((inIdx) => (
            <div key={inIdx} className="grid grid-cols-[44px_1fr] items-center gap-2">
              <span className="text-[10px] text-text-secondary tabular-nums">
                IN {String(inIdx + 1).padStart(2, '0')}
              </span>
              <CanvasMeter channelIndex={inIdx} orientation="horizontal" armed source="input" />
            </div>
          ))}
        </div>
      </div>
    </aside>
  );
}
