import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useTransportStore } from '../../stores/transportStore';

const WINDOWS: Array<{ secs: 30 | 120 | 300; label: string }> = [
  { secs: 30, label: '30s' },
  { secs: 120, label: '2m' },
  { secs: 300, label: '5m' },
];

/**
 * Time-Machine Rolling SSD Rehearsal Buffer control (`SIGNATURE_FEATURES.md` §3).
 * Converts buffered rehearsal audio into a tagged BWF/iXML Wild take in 1 tap.
 */
export function TimeMachineControl() {
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const { timeMachine, setTimeMachineWindow, saveTimeMachineRehearsal } = useIntelligenceStore();

  const label =
    WINDOWS.find((w) => w.secs === timeMachine.captureWindowSecs)?.label ??
    `${timeMachine.captureWindowSecs}s`;

  return (
    <div className="flex items-center gap-1 font-mono text-[10px]">
      <select
        value={timeMachine.captureWindowSecs}
        onChange={(e) => setTimeMachineWindow(Number(e.target.value) as 30 | 120 | 300)}
        disabled={isRecording}
        aria-label="Time-Machine Window"
        className="bg-bg-inset border border-border-soft px-1 py-0.5 text-[10px] text-text-secondary"
        title="Time-Machine rehearsal capture duration (30s / 2m / 5m)"
      >
        {WINDOWS.map((w) => (
          <option key={w.secs} value={w.secs}>
            TM {w.label}
          </option>
        ))}
      </select>
      <button
        type="button"
        disabled={isRecording || !timeMachine.armed}
        onClick={() => saveTimeMachineRehearsal(isRecording)}
        className="hw-key px-2 py-1 text-[10px] font-mono border-status-info text-status-info"
        title={`Save last ${label} from rolling SSD rehearsal buffer to BWF/iXML`}
      >
        SAVE LAST {label.toUpperCase()}
      </button>
      {timeMachine.lastSavedMessage && (
        <span className="text-[10px] text-status-ok truncate max-w-[180px]">
          {timeMachine.lastSavedMessage}
        </span>
      )}
    </div>
  );
}
