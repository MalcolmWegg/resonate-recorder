import { useState } from 'react';
import { useRolling } from '../../hooks/useRolling';
import { triggerNewRollAction } from '../../stores/actions';
import { nextRollCode, useSlateStore } from '../../stores/slateStore';
import { ConfirmDialog } from '../common/ConfirmDialog';

export function RollSelector() {
  const roll = useSlateStore((s) => s.roll);
  const isRecording = useRolling();
  const [asking, setAsking] = useState(false);

  return (
    <div className="flex items-center gap-1.5 bg-bg-inset border border-border-hard p-1">
      <div className="flex flex-col px-1.5">
        <span className="font-mono text-[9px] text-text-muted uppercase">ROLL</span>
        <span className="font-mono text-sm font-bold text-text-primary tabular-nums">{roll}</span>
      </div>
      <button
        type="button"
        disabled={isRecording}
        onClick={() => setAsking(true)}
        className="hw-key min-h-[44px] px-2.5 text-[11px]"
        title="Close this roll and go on with the next (its reports and checksums are written)"
      >
        NEW ROLL
      </button>
      {asking && !isRecording && (
        <ConfirmDialog
          title={`Close roll ${roll}?`}
          message={`The next takes go to roll ${nextRollCode(roll)}. The reports and checksums of roll ${roll} are written now.`}
          confirmLabel={`START ${nextRollCode(roll)}`}
          onConfirm={() => {
            setAsking(false);
            triggerNewRollAction();
          }}
          onCancel={() => setAsking(false)}
        />
      )}
    </div>
  );
}
