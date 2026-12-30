import type { PreflightItem } from '../../ipc/types';

/** One field per check: what was measured, and what to do about it. */
export function PreflightItems({ items }: { items: PreflightItem[] }) {
  return (
    <div className="grid grid-cols-1 md:grid-cols-2 gap-1.5 max-h-[26vh] overflow-y-auto">
      {items.map((item) => {
        const color =
          item.status === 'Fail'
            ? 'border-status-rec text-status-rec'
            : item.status === 'Warn'
              ? 'border-status-warn text-status-warn'
              : item.status === 'Unknown'
                ? 'border-border-soft text-text-muted'
                : 'border-status-ok text-status-ok';
        return (
          <div
            key={item.id}
            className="flex items-center justify-between bg-bg-inset border border-border-soft px-2 py-1.5 font-mono text-xs"
          >
            <div>
              <div className="font-bold text-text-primary">{item.label}</div>
              <div className="text-[11px] text-text-secondary">{item.detail}</div>
              {item.remediation && (item.status === 'Fail' || item.status === 'Warn') && (
                <div className="text-[11px] text-text-primary">→ {item.remediation}</div>
              )}
            </div>
            <span className={`px-1.5 py-0.5 border text-[10px] font-bold ${color}`}>
              {item.status === 'Unknown' ? 'N/A' : item.status.toUpperCase()}
            </span>
          </div>
        );
      })}
    </div>
  );
}
