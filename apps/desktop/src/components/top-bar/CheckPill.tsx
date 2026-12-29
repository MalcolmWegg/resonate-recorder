import { useTakeCheck } from '../../hooks/useTakeCheck';
import { useTransportStore } from '../../stores/transportStore';

/** Trouble in the take that rolls, or in the newest one. Nothing when there is none. */
export function CheckPill() {
  const { check } = useTakeCheck(null);
  const rolling = useTransportStore((s) => s.transport === 'recording');
  const report = rolling ? (check?.now?.takeId === '' ? check.now : null) : check?.latest;
  if (!report?.found.length) return null;
  const last = report.found.reduce((a, b) => (b.sec > a.sec ? b : a));
  const count = report.found.length + report.more;
  return (
    <div
      data-testid="check-pill"
      className="flex items-center gap-1.5 border border-status-warn px-2 py-0.5 bg-bg-inset font-mono text-[10px] text-status-warn tabular-nums"
      title={`${rolling ? 'This take' : 'The newest take'}: ${count} places to listen to, in PLAYBACK. The last one: ${last.name} ${last.kind} ${last.tc} ${last.detail}`}
    >
      <span className="font-semibold">CHECK {count}</span>
      <span className="max-w-[130px] truncate">
        {last.name} {last.kind}
      </span>
    </div>
  );
}
