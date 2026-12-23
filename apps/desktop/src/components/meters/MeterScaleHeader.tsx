import { clearClipsAction } from '../../stores/actions';
import { TimeMachineControl } from '../intelligence/TimeMachineControl';
import { useLayoutStore } from '../../stores/layoutStore';
import { useMonitorStore } from '../../stores/monitorStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';

const SCALE_MARKS = ['-60', '-48', '-36', '-24', '-20', '-12', '-6', '-3', '0'];

export function MeterScaleHeader() {
  const { tracks, armedOnly, toggleArmedOnly, clearAllSolos, setAllArmed, showAllTracks } = useTracksStore();
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const { meterTap, setMeterTap } = useMonitorStore();
  const { meterOrientation, toggleMeterOrientation, rowDensity, cycleRowDensity } = useLayoutStore();

  const armable = tracks.filter((t) => !t.ltcChannel);
  const armedCount = armable.filter((t) => t.armed).length;
  const allArmed = armable.length > 0 && armedCount === armable.length;
  const soloCount = tracks.filter((t) => t.solo || t.pfl).length;
  const hiddenCount = tracks.filter((t) => t.hidden).length;

  return (
    <div className="flex flex-wrap items-center justify-between gap-2 px-2 py-1 bg-bg-panel border-b border-border-hard">
      <div className="flex items-center gap-1.5 flex-wrap">
        <span className="font-mono text-[11px] font-bold text-text-secondary uppercase">
          TRACKS ({armedCount}/{armable.length} ARMED)
        </span>
        <button
          type="button"
          disabled={isRecording}
          onClick={() => setAllArmed(!allArmed, isRecording)}
          className="hw-key px-2 py-1 text-[10px] font-mono text-text-secondary"
          title="Q80: Arm or Disarm all non-LTC tracks (or Shift+Click / drag-swipe ARM column)"
        >
          {allArmed ? 'DISARM ALL' : 'ARM ALL'}
        </button>
        <button
          type="button"
          onClick={toggleArmedOnly}
          className={`hw-key px-2 py-1 text-[10px] font-mono ${
            armedOnly ? 'border-border-active text-border-active bg-bg-inset' : 'text-text-secondary'
          }`}
          title="Q82: Toggle ALL CH vs ARMED ONLY roll focus"
        >
          {armedOnly ? 'ARMED ONLY' : 'ALL CH'}
        </button>
        <button
          type="button"
          onClick={cycleRowDensity}
          className="hw-key px-2 py-1 text-[10px] font-mono text-text-secondary"
          title="Q75: Cycle track row density (COMPACT / NORMAL / LARGE)"
        >
          {rowDensity.toUpperCase()}
        </button>
        <button
          type="button"
          onClick={toggleMeterOrientation}
          className="hw-key px-2 py-1 text-[10px] font-mono text-text-secondary"
          title="Q74: Toggle Horizontal / Vertical meters (Ctrl+M)"
        >
          {meterOrientation === 'horizontal' ? 'H / V: H' : 'H / V: V'}
        </button>
        <button
          type="button"
          onClick={() => setMeterTap(meterTap === 'PRE_FADER' ? 'POST_FADER' : 'PRE_FADER')}
          aria-pressed={meterTap === 'POST_FADER'}
          className={`hw-key min-w-[44px] px-2 py-1 text-[10px] font-mono ${
            meterTap === 'POST_FADER' ? 'border-status-warn text-status-warn' : 'text-text-secondary'
          }`}
          title="Q50: PRE = the level that is recorded. POST = what the faders leave of it for the mix"
        >
          {meterTap === 'PRE_FADER' ? 'PRE' : 'POST'}
        </button>
      </div>

      <div className="hidden xl:flex items-center gap-3 font-mono text-[10px] text-text-muted tabular-nums">
        {SCALE_MARKS.map((m) => (
          <span key={m} className={m === '-20' ? 'text-text-primary font-bold' : ''}>
            {m}
          </span>
        ))}
        <span>dBFS</span>
      </div>

      <div className="flex items-center gap-1.5">
        {hiddenCount > 0 && (
          <button
            type="button"
            onClick={showAllTracks}
            className="hw-key px-2 py-1 text-[10px] font-mono border-border-active text-border-active"
          >
            SHOW HIDDEN ({hiddenCount})
          </button>
        )}
        <TimeMachineControl />
        <button
          type="button"
          onClick={clearAllSolos}
          disabled={soloCount === 0}
          className={`hw-key px-2 py-1 text-[10px] font-mono ${
            soloCount > 0 ? 'border-status-warn text-status-warn' : 'text-text-muted'
          }`}
        >
          CLR SOLOS {soloCount > 0 ? `(${soloCount})` : ''}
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
