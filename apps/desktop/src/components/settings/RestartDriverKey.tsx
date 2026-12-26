import { pressRestartDriver, useRestartHint } from '../../stores/restartDriver';

export function RestartDriverKey({ live }: { live: boolean }) {
  const asking = useRestartHint((s) => s.asking);
  return (
    <button
      type="button"
      disabled={!live}
      onClick={pressRestartDriver}
      title="Sound is robotic, crackles or is on the wrong channels: close the driver and start it again (Ctrl+Shift+D). While recording: press twice; the take goes on with a short silence."
      className={`px-2.5 py-1 border disabled:opacity-50 ${
        asking
          ? 'bg-status-warn text-text-inverse border-status-warn'
          : 'bg-bg-inset border-border-hard hover:border-border-active text-text-primary'
      }`}
    >
      {asking ? 'AGAIN: RESTART IT' : 'RESTART DRIVER'}
    </button>
  );
}
