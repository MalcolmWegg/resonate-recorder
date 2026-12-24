import { useDiagnosticsStore } from '../../stores/diagnosticsStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';

function formatEstimatedHours(freeGb: number, armedTracks: number, sampleRate: number, bitDepth: number): {
  label: string;
  hours: number;
} {
  const ch = Math.max(1, armedTracks);
  const bytesPerSec = ch * sampleRate * (bitDepth / 8);
  const totalBytes = Math.max(0, freeGb) * 1024 * 1024 * 1024;
  const secs = totalBytes / Math.max(1, bytesPerSec);
  const hours = secs / 3600;
  const h = Math.floor(hours);
  const m = Math.floor((hours - h) * 60);
  return { label: `${h}h${String(m).padStart(2, '0')}m`, hours };
}

/** Q106: Top-Bar Drive Pills with real free GB, estimated recording hours at current rate/tracks, and green/amber/red fill bar. */
export function DriveStatusPills({ compact = false }: { compact?: boolean }) {
  const drives = useDiagnosticsStore((s) => s.drives);
  const armedCount = useTracksStore((s) => s.tracks.filter((t) => t.armed && !t.ltcChannel).length);
  const sampleRate = useTransportStore((s) => s.sampleRate);
  const bitDepth = useTransportStore((s) => s.bitDepth);

  return (
    <div className="flex items-center gap-1.5">
      {drives.map((d) => {
        const est = formatEstimatedHours(d.freeGb, armedCount, sampleRate, bitDepth);
        const lowSpace = est.hours < 4 || d.freeGb < 25;
        const warnSpace = est.hours < 12 || d.freeGb < 80;
        const badgeColor =
          d.status === 'FAULT' || lowSpace
            ? 'border-status-rec text-status-rec'
            : d.status === 'WARN' || warnSpace
              ? 'border-status-warn text-status-warn'
              : d.status === 'EJECTED'
                ? 'border-border-hard text-text-muted'
                : 'border-status-ok text-status-ok';
        const fillColor =
          d.status === 'FAULT' || lowSpace
            ? 'bg-status-rec'
            : d.status === 'WARN' || warnSpace
              ? 'bg-status-warn'
              : 'bg-status-ok';
        // A full bar is 24 hours of recording as the cart is set now.
        const freePct = Math.max(6, Math.min(100, Math.round((est.hours / 24) * 100)));

        return (
          <div
            key={d.id}
            data-testid={`drive-pill-${d.role.toLowerCase()}`}
            className={`flex flex-col border px-2 py-0.5 bg-bg-inset font-mono text-[10px] tabular-nums ${badgeColor}`}
            title={`${d.role}: ${d.label} (${d.path}) • ${d.freeGb.toFixed(0)} GB free • ~${est.label} @ ${armedCount}ch ${sampleRate / 1000}kHz/${bitDepth}b`}
          >
            <div className="flex items-center gap-1.5">
              <span className="font-semibold">{`${compact ? '' : 'DRV '}${d.role === 'PRIMARY' ? 'A' : 'B'}`}</span>
              {!compact && <span className="text-text-primary">{Math.round(d.freeGb)}GB</span>}
              <span className="text-text-secondary">{d.status === 'EJECTED' ? 'EJECTED' : est.label}</span>
            </div>
            <div className="w-full h-[3px] bg-bg-base mt-0.5 overflow-hidden">
              <div className={`h-full ${fillColor}`} style={{ width: `${freePct}%` }} />
            </div>
          </div>
        );
      })}
    </div>
  );
}
