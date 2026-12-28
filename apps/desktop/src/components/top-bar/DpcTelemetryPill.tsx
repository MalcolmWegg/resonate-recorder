import { useEffect, useState } from 'react';
import { getLatestMeterFrame } from '../../ipc/meterBus';

export function DpcTelemetryPill({ compact = false }: { compact?: boolean }) {
  const [snap, setSnap] = useState(() => {
    const f = getLatestMeterFrame();
    return { peak: f.dpcPeakUs, p99: f.dpcP99Us, sev: f.dpcSeverity };
  });

  useEffect(() => {
    const id = window.setInterval(() => {
      const f = getLatestMeterFrame();
      setSnap((old) =>
        old.peak === f.dpcPeakUs && old.p99 === f.dpcP99Us && old.sev === f.dpcSeverity
          ? old
          : { peak: f.dpcPeakUs, p99: f.dpcP99Us, sev: f.dpcSeverity },
      );
    }, 500);
    return () => window.clearInterval(id);
  }, []);

  const color =
    snap.sev === 'RED'
      ? 'border-status-rec text-status-rec'
      : snap.sev === 'AMBER'
        ? 'border-status-warn text-status-warn'
        : snap.sev === 'NONE'
          ? 'border-border-hard text-text-muted'
          : 'border-status-ok text-status-ok';

  return (
    <div
      className={`flex items-center gap-1.5 border px-2 py-1 bg-bg-inset font-mono text-[11px] tabular-nums ${color}`}
      title={`Real-time audio callback DPC/ISR jitter (P99 / Peak): ${snap.p99} / ${snap.peak} µs`}
    >
      <span className="inline-block w-2 h-2 bg-current" />
      <span>{compact ? 'DPC' : `DPC ${snap.sev === 'NONE' ? '--' : `${snap.p99}µs`}`}</span>
    </div>
  );
}
