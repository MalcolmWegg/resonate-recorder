import { clearClipsAction } from '../../stores/actions';
import { TimeMachineControl } from '../intelligence/TimeMachineControl';
import { useLayoutStore } from '../../stores/layoutStore';
import { useMonitorStore } from '../../stores/monitorStore';
import { useTracksStore } from '../../stores/tracksStore';

const SCALE_MARKS = ['-60', '-48', '-36', '-24', '-20', '-12', '-6', '-3', '0'];

export function MeterScaleHeader() {
  const { tracks, armedOnly, toggleArmedOnly, clearAllSolos } = useTracksStore();
  const { meterTap, setMeterTap } = useMonitorStore();
  const { meterOrientation, toggleMeterOrientation } = useLayoutStore();

  const armedCount = tracks.filter((t) => t.armed && !t.ltcChannel).length;
  const soloCount = tracks.filter((t) => t.solo || t.pfl).length;

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 px-2 py-1 bg-bg-panel border-b border-border-hard">
      <div className="flex items-center gap-1.5">
        <span className="font-mono text-[11px] font-bold text-text-secondary uppercase">
          TRACKS ({armedCount} ARMED / {tracks.length})
        </span>
        <button
          type="button"
          onClick={toggleArmedOnly}
          className={`hw-key px-2 py-1 text-[10px] font-mono ${
            armedOnly ? 'border-border-active text-border-active bg-bg-inset' : 'text-text-secondary'
          }`}
          title="Q15: Show armed tracks only"
        >
          ARMED ONLY
        </button>
        <button
          type="button"
          onClick={() => setMeterTap(meterTap === 'PRE_FADER' ? 'POST_FADER' : 'PRE_FADER')}
          className="hw-key px-2 py-1 text-[10px] font-mono text-text-secondary"
          title="Q50: Toggle Pre-Fader ISO vs Post-Fader Mix metering"
        >
          {meterTap === 'PRE_FADER' ? 'PRE-FADER' : 'POST-FADER'}
        </button>
        <button
          type="button"
          onClick={toggleMeterOrientation}
          className="hw-key px-2 py-1 text-[10px] font-mono text-text-secondary"
          title="Toggle Horizontal / Vertical meters (Ctrl+M)"
        >
          {meterOrientation === 'horizontal' ? 'HORIZ' : 'VERT'}
        </button>
      </div>

      <div className="hidden lg:flex items-center gap-3 font-mono text-[10px] text-text-muted tabular-nums">
        {SCALE_MARKS.map((m) => (
          <span key={m} className={m === '-20' ? 'text-text-primary font-bold' : ''}>
            {m}
          </span>
        ))}
        <span>dBFS</span>
      </div>

      <div className="flex items-center gap-1.5">
        <TimeMachineControl />
        <button
          type="button"
          onClick={clearAllSolos}
          disabled={soloCount === 0}
          className={`hw-key px-2 py-1 text-[10px] font-mono ${
            soloCount > 0 ? 'border-status-warn text-status-warn' : 'text-text-muted'
          }`}
        >
          CLEAR SOLOS {soloCount > 0 ? `(${soloCount})` : ''}
        </button>
        <button
          type="button"
          onClick={() => clearClipsAction()}
          className="hw-key px-2 py-1 text-[10px] font-mono text-status-rec border-status-recDim"
          title="Clear all red clip latches (Alt+C)"
        >
          CLR CLIPS
        </button>
      </div>
    </div>
  );
}
