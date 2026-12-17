import { useIntelligenceStore } from '../../stores/intelligenceStore';

/**
 * Real-Time Mix Guardian QC Radar strip (`SIGNATURE_FEATURES.md` §2).
 * Strictly non-blocking while rolling (`DESIGN_PHILOSOPHY.md` §3).
 */
export function QcRadarBar() {
  const qcMarkers = useIntelligenceStore((s) => s.qcMarkers);
  const dismissQcMarker = useIntelligenceStore((s) => s.dismissQcMarker);

  if (qcMarkers.length === 0) {
    return null;
  }

  return (
    <section
      aria-label="Mix Guardian QC Radar"
      className="flex items-center gap-1.5 px-2 py-1 bg-bg-inset border-b border-border-hard overflow-x-auto"
    >
      <span className="font-mono text-[10px] font-bold uppercase text-status-warn shrink-0">
        QC RADAR ({qcMarkers.length})
      </span>
      <div className="flex items-center gap-1.5 min-w-0">
        {qcMarkers.map((m) => {
          const critical = m.severity === 'critical';
          return (
            <div
              key={m.id}
              className={`flex items-center gap-1.5 px-1.5 py-0.5 border font-mono text-[10px] shrink-0 ${
                critical
                  ? 'border-status-rec text-status-rec bg-bg-panel'
                  : 'border-status-warn text-status-warn bg-bg-panel'
              }`}
              title={m.detail}
            >
              <span className="font-bold">{m.badge}</span>
              <span className="text-text-primary">{m.channelName}</span>
              <span className="text-text-muted tabular-nums">{m.timecode}</span>
              <button
                type="button"
                onClick={() => dismissQcMarker(m.id)}
                aria-label={`Dismiss QC marker ${m.badge} on ${m.channelName}`}
                className="px-1 text-text-muted hover:text-text-primary"
              >
                ×
              </button>
            </div>
          );
        })}
      </div>
    </section>
  );
}
