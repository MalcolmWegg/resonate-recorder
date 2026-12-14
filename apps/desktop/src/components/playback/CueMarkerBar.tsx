import type { ShowCueItem } from '../../ipc/types';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore';

interface CueMarkerBarProps {
  cue: ShowCueItem;
}

export function CueMarkerBar({ cue }: CueMarkerBarProps) {
  const { showPositionSec, setShowPositionSec, abLoopEnabled, abLoopStartSec, abLoopEndSec } =
    useDiagnosticsStore();

  return (
    <div className="bg-bg-panel border border-border-hard p-2.5 flex flex-col gap-2">
      <div className="flex items-center justify-between font-mono text-xs">
        <span className="font-bold text-text-primary">{cue.title}</span>
        <span className="text-text-secondary tabular-nums">
          POS {showPositionSec.toFixed(1)}s / {cue.durationSec}s • LTC OFFSET {cue.ltcOffset}
        </span>
      </div>

      <div className="relative flex flex-col gap-1">
        <input
          type="range"
          min={0}
          max={cue.durationSec}
          step={0.1}
          value={showPositionSec}
          onChange={(e) => setShowPositionSec(Number(e.target.value))}
          aria-label="Show Cue Timeline"
          className="w-full accent-border-active"
        />
        {abLoopEnabled && (
          <div className="font-mono text-[10px] text-status-warn">
            A-B LOOP ACTIVE: {abLoopStartSec}s → {abLoopEndSec}s
          </div>
        )}
      </div>

      <div className="flex flex-wrap gap-1.5">
        {cue.markers.map((m) => (
          <button
            key={m.id}
            type="button"
            onClick={() => setShowPositionSec(m.sec)}
            className="hw-key min-h-[38px] px-3 text-[11px] font-mono"
          >
            {m.label} ({m.sec}s)
          </button>
        ))}
      </div>
    </div>
  );
}
