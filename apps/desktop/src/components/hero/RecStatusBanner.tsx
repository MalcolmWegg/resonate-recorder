import { useFalseHint } from '../../stores/falsePress';
import { useRestartHint } from '../../stores/restartDriver';
import { useSpaceHint } from '../../stores/spaceStop';
import { useTransportStore } from '../../stores/transportStore';

export function RecStatusBanner() {
  const { transport, preRollEnabled, preRollSecs, toneActive, banners, hideBanner } =
    useTransportStore();
  const spaceHint = useSpaceHint((s) => s.shown);
  const falseHint = useFalseHint((s) => s.asking);
  const restartHint = useRestartHint((s) => s.asking);

  return (
    <div className="flex flex-col">
      {transport === 'recording' && (
        <div
          role="status"
          className="flex items-center justify-between px-3 py-1 bg-status-rec text-white font-mono text-xs font-bold tracking-wider uppercase"
        >
          <span>
            {falseHint
              ? '● STILL RECORDING — PRESS FALSE TAKE AGAIN TO STOP AND MARK IT FALSE'
              : restartHint
                ? '● STILL RECORDING — PRESS RESTART DRIVER AGAIN: ABOUT HALF A SECOND OF SILENCE'
                : spaceHint
                  ? '● STILL RECORDING — TAP SPACE TWICE QUICKLY TO STOP'
                  : '● RECORDING ACTIVE — LIVE-ROLL LOCKS ENGAGED (SR / DRIVES / ARM LOCKED)'}
          </span>
          <span>PRE-ROLL {preRollEnabled ? `${preRollSecs}s` : 'OFF'}</span>
        </div>
      )}
      {toneActive && (
        <div
          role="status"
          className="tone-pulse flex items-center justify-between px-3 py-1 bg-status-tone text-white font-mono text-xs font-bold tracking-wider uppercase"
        >
          <span>1 kHz REFERENCE TONE ACTIVE (-20 dBFS)</span>
          <span>AUTO-OFF ON REC UNLESS HOLD ENABLED</span>
        </div>
      )}
      {banners.map((b) => {
        const style =
          b.severity === 'CRITICAL'
            ? // Solid red is for a rolling take only.
              'bg-black text-white border-2 border-status-rec'
            : b.severity === 'WARNING'
              ? 'bg-status-warn text-text-inverse'
              : 'bg-bg-raised text-border-active border-b border-border-active';
        return (
          <div
            key={b.id}
            role="alert"
            className={`flex items-center justify-between px-3 py-1 font-mono text-xs font-bold ${style}`}
          >
            <span>{b.message}</span>
            <button
              type="button"
              onClick={() => hideBanner(b)}
              className="px-2 py-0.5 border border-current text-[10px]"
            >
              DISMISS
            </button>
          </div>
        );
      })}
    </div>
  );
}
