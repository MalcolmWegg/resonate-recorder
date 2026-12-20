import { triggerNewRollAction } from '../../stores/actions';
import { useSlateStore } from '../../stores/slateStore';
import { useTransportStore } from '../../stores/transportStore';

export function RollSelector() {
  const roll = useSlateStore((s) => s.roll);
  const isRecording = useTransportStore((s) => s.transport === 'recording');

  return (
    <div className="flex items-center gap-1.5 bg-bg-inset border border-border-hard p-1">
      <div className="flex flex-col px-1.5">
        <span className="font-mono text-[9px] text-text-muted uppercase">ROLL</span>
        <span className="font-mono text-sm font-bold text-text-primary tabular-nums">{roll}</span>
      </div>
      <button
        type="button"
        disabled={isRecording}
        onClick={triggerNewRollAction}
        className="hw-key min-h-[44px] px-2.5 text-[11px]"
        title="Advance to the next roll (export the closed roll's reports from Reports)"
      >
        NEW ROLL
      </button>
    </div>
  );
}
