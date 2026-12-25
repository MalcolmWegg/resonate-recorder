import {
  startRecordingAction,
  stopRecordingAction,
  toggleToneAction,
} from '../../stores/actions';
import { pressFalseTake, useFalseHint } from '../../stores/falsePress';
import { useSlateStore } from '../../stores/slateStore';
import { useTransportStore } from '../../stores/transportStore';

/**
 * Primary transport & one-tap take action strip (Section 5: NO standalone Circle button;
 * >=44x44px touch targets; >=8px gap between destructive/mutually-exclusive keys).
 */
export function TransportActions() {
  const { transport, preRollEnabled, preRollSecs, cyclePreRollSecs, toneActive } =
    useTransportStore();
  const { wildArmed, toggleWildArmed } = useSlateStore();
  const isRec = transport === 'recording';
  const falseAgain = useFalseHint((s) => s.asking);

  return (
    <div className="flex flex-nowrap items-center gap-1.5" aria-label="Transport Keys">
      <button
        type="button"
        onClick={() => void startRecordingAction()}
        aria-label="Record"
        className={`hw-key min-w-[84px] min-h-[44px] px-3 text-sm font-mono font-bold whitespace-nowrap ${
          isRec
            ? 'bg-status-rec text-white border-status-rec'
            : 'bg-status-recDim text-text-primary border-status-rec hover:bg-status-rec hover:text-white'
        }`}
      >
        ● REC
      </button>

      <button
        type="button"
        onClick={() => void stopRecordingAction()}
        aria-label="Stop"
        className="hw-key min-w-[76px] min-h-[44px] px-3 text-sm font-mono whitespace-nowrap"
      >
        ■ STOP
      </button>

      <button
        type="button"
        onClick={cyclePreRollSecs}
        disabled={isRec}
        className={`hw-key min-w-[68px] min-h-[44px] px-2.5 text-xs font-mono whitespace-nowrap disabled:opacity-60 ${
          preRollEnabled ? 'border-status-warn text-status-warn' : 'text-text-muted'
        }`}
        title="Cycle RAM Pre-Roll buffer: 5s / 10s / 15s / OFF (zero drive wear)"
      >
        PRE {preRollEnabled ? `${preRollSecs}s` : 'OFF'}
      </button>

      {/* >=8px separation between REC/STOP group and destructive take-tag keys */}
      <div className="w-px self-stretch mx-1 bg-border-soft" aria-hidden="true" />

      <button
        type="button"
        onClick={pressFalseTake}
        className={`hw-key min-h-[44px] px-3 text-xs font-mono whitespace-nowrap border-status-falseTake ${
          falseAgain ? 'bg-status-falseTake text-text-inverse' : 'text-status-falseTake'
        }`}
        title="Mark the last take as FALSE in the list and in its file, and use its number again (Ctrl+F). While recording: press twice, it also stops the take."

      >
        {falseAgain ? 'AGAIN: STOP + FALSE' : 'FALSE TAKE'}
      </button>

      <button
        type="button"
        onClick={toggleWildArmed}
        disabled={isRec}
        className={`hw-key min-w-[60px] min-h-[44px] px-3 text-xs font-mono whitespace-nowrap disabled:opacity-60 ${
          wildArmed
            ? 'bg-status-wild text-white border-status-wild'
            : 'border-status-wild text-status-wild'
        }`}
        title="Wild Track (does not advance Scene Take counter, Ctrl+W)"
      >
        WILD
      </button>

      <button
        type="button"
        onClick={toggleToneAction}
        className={`hw-key min-h-[44px] px-2.5 text-xs font-mono whitespace-nowrap ${
          toneActive
            ? 'bg-status-tone text-white border-status-tone'
            : 'text-text-secondary'
        }`}
        title="1 kHz Reference Tone (-20 dBFS)"
      >
        1kHz TONE
      </button>
    </div>
  );
}
