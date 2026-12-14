import { useDiagnosticsStore } from '../../stores/diagnosticsStore';

export function DriveStatusPills() {
  const drives = useDiagnosticsStore((s) => s.drives);

  return (
    <div className="flex items-center gap-1.5">
      {drives.map((d) => {
        const badgeColor =
          d.status === 'FAULT'
            ? 'border-status-rec text-status-rec'
            : d.status === 'WARN'
              ? 'border-status-warn text-status-warn'
              : d.status === 'EJECTED'
                ? 'border-border-hard text-text-muted'
                : 'border-status-ok text-status-ok';
        return (
          <div
            key={d.id}
            className={`flex items-center gap-1.5 border px-2 py-1 bg-bg-inset font-mono text-[11px] tabular-nums ${badgeColor}`}
            title={`${d.role}: ${d.label} (${d.path}) • ${d.volumeGuid}`}
          >
            <span className="font-semibold">{d.role === 'PRIMARY' ? 'DRV A' : 'DRV B'}</span>
            <span className="text-text-primary">{d.remainingHhmm}</span>
            <span className="text-text-muted">{d.status === 'EJECTED' ? 'EJECTED' : `Q${d.queuePct}%`}</span>
          </div>
        );
      })}
    </div>
  );
}
