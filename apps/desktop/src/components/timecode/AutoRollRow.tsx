import { isTauriRuntime } from '../../ipc/daemonClient';
import { useTcStore } from '../../stores/tcStore';
import { AUTO_ROLL_HELP } from './autoRollText';

/** Can be switched at any time: switching it off never ends a take. */
export function AutoRollRow() {
  const phase = useTcStore((s) => s.autoRoll);
  const setAutoRoll = useTcStore((s) => s.setAutoRoll);
  if (!isTauriRuntime()) return null;
  const on = phase !== 'off';
  return (
    <section aria-label="Auto-Roll" className="flex items-center gap-3">
      <button
        type="button"
        aria-pressed={on}
        onClick={() => void setAutoRoll(!on)}
        className={`hw-key min-h-[44px] px-3 text-xs shrink-0 ${on ? 'bg-status-accent text-text-inverse border-status-accent' : ''}`}
      >
        AUTO-ROLL {on ? 'ON' : 'OFF'}
      </button>
      <p className="flex-1 text-xs text-text-secondary">{AUTO_ROLL_HELP[phase]}</p>
    </section>
  );
}
