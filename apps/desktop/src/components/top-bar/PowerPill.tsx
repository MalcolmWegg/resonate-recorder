import { useDiagnosticsStore } from '../../stores/diagnosticsStore';

function timeLeft(minutes: number): string {
  return `${Math.floor(minutes / 60)}h${String(minutes % 60).padStart(2, '0')}m`;
}

/** The computer's battery. Nothing is shown on a computer without one. */
export function PowerPill() {
  const power = useDiagnosticsStore((s) => s.power);
  if (!power) return null;
  const { onBattery, percent, minutesLeft } = power;
  const low = onBattery && percent !== null && percent <= 25;
  const color = low
    ? 'border-status-rec text-status-rec'
    : onBattery
      ? 'border-status-warn text-status-warn'
      : 'border-status-ok text-status-ok';
  const left = percent === null ? '--' : `${percent}%`;
  const title = onBattery
    ? `Running on the battery: ${left} left${minutesLeft === null ? '' : `, about ${timeLeft(minutesLeft)}`}`
    : `Power supply connected, battery ${left}`;
  return (
    <div
      data-testid="power-pill"
      className={`flex items-center gap-1 border px-2 py-1 bg-bg-inset font-mono text-[11px] tabular-nums whitespace-nowrap ${color}`}
      title={title}
    >
      <span className="font-semibold">{onBattery ? 'BATT' : 'AC'}</span>
      <span>{left}</span>
    </div>
  );
}
