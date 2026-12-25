import type { TrackRadio } from '../../ipc/bridges';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useRadioStore } from '../../stores/radioStore';
import { batteryText, hours, signalBars } from './radioText';

function details(r: TrackRadio): string {
  return [
    r.name,
    r.frequencyMhz !== null && `${r.frequencyMhz.toFixed(3)} MHz`,
    r.linked === false ? 'no transmitter is heard' : r.rfDbm !== null && `${r.rfDbm} dBm`,
    r.antennas && `antenna ${r.antennas}`,
    batteryText(r) && `battery ${batteryText(r)}`,
    r.batteryMinutes !== null && `${hours(r.batteryMinutes)} h left`,
    r.muted && 'muted at the transmitter',
  ]
    .filter(Boolean)
    .join(' · ');
}

function Radio({ r }: { r: TrackRadio }) {
  const bars = r.linked === false ? 0 : signalBars(r.rfDbm);
  const lost = r.linked === false;
  return (
    <div
      aria-label={`Radio mic: ${details(r)}`}
      title={details(r)}
      className={`flex items-center gap-1 px-1 py-0.5 border bg-bg-inset ${
        lost || r.batteryLow ? 'border-status-rec text-status-rec' : 'border-border-soft text-text-secondary'
      }`}
    >
      <span className="flex items-end gap-[1px] h-2.5">
        {[1, 2, 3, 4].map((n) => (
          <span
            key={n}
            style={{ height: `${n * 2 + 2}px` }}
            className={`w-[2px] ${n <= bars ? 'bg-status-ok' : 'bg-border-hard'}`}
          />
        ))}
      </span>
      <span className={r.batteryLow ? 'font-bold' : ''}>{lost ? 'OFF' : (batteryText(r) ?? '')}</span>
      {r.muted && <span className="text-status-warn font-bold">M</span>}
    </div>
  );
}

/** Signal and battery of the track's radio mic, and who speaks now and next in the sides. */
export function RfOverlayBadge({ trackIndex }: { trackIndex: number }) {
  const radio = useRadioStore((s) => s.byTrack[trackIndex]);
  const speaks = useIntelligenceStore((s) => s.activeSpeakerTracks.includes(trackIndex));
  const next = useIntelligenceStore((s) => s.nextSpeakerTracks.includes(trackIndex));
  if (!radio && !speaks && !next) return <div className="w-full" aria-hidden="true" />;
  return (
    <div className="flex items-center justify-end gap-1 font-mono text-[9px] tabular-nums">
      {speaks && (
        <span className="px-1 py-0.5 border border-status-ok text-status-ok font-bold" title="Sides Auto-Follow: currently speaking">
          LIVE
        </span>
      )}
      {!speaks && next && (
        <span className="px-1 py-0.5 border border-status-accent text-status-accent font-bold" title="Sides Auto-Follow: next speaker cue">
          NEXT
        </span>
      )}
      {radio && <Radio r={radio} />}
    </div>
  );
}
