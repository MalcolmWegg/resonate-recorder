import { useIntelligenceStore } from '../../stores/intelligenceStore';

interface RfOverlayBadgeProps {
  trackIndex: number;
}

/**
 * Compact Live Wireless RF + TX Battery overlay (`SIGNATURE_FEATURES.md` §5)
 * and Sides Auto-Follow active/next speaker badge (`SIDES_INTEGRATION.md` §4, Q51).
 */
export function RfOverlayBadge({ trackIndex }: RfOverlayBadgeProps) {
  const rf = useIntelligenceStore((s) => s.rfByTrack[trackIndex]);
  const isActiveSpeaker = useIntelligenceStore((s) => s.activeSpeakerTracks.includes(trackIndex));
  const isNextSpeaker = useIntelligenceStore((s) => s.nextSpeakerTracks.includes(trackIndex));

  if (!rf && !isActiveSpeaker && !isNextSpeaker) {
    return <div className="w-full" aria-hidden="true" />;
  }

  const bars = rf ? Math.max(1, Math.min(4, Math.ceil(rf.rfPercent / 25))) : 0;
  const battAlert = rf?.lowBatteryAlert ?? false;
  const rfAlert = rf?.rfDropout ?? false;

  return (
    <div className="flex items-center justify-end gap-1 font-mono text-[9px] tabular-nums">
      {isActiveSpeaker && (
        <span
          className="px-1 py-0.5 border border-status-ok text-status-ok font-bold"
          title="Sides Auto-Follow: currently speaking"
        >
          LIVE
        </span>
      )}
      {!isActiveSpeaker && isNextSpeaker && (
        <span
          className="px-1 py-0.5 border border-status-accent text-status-accent font-bold"
          title="Sides Auto-Follow: next speaker cue"
        >
          NEXT
        </span>
      )}
      {rf && (
        <div
          className={`flex items-center gap-1 px-1 py-0.5 border ${
            rfAlert || battAlert
              ? 'border-status-rec text-status-rec bg-bg-inset'
              : 'border-border-soft text-text-secondary bg-bg-inset'
          }`}
          title={`${rf.receiverId} CH${rf.rxChannel} ${rf.frequencyMhz.toFixed(3)} MHz | RF ${rf.rfLevelDbm} dBm | TX Batt ${rf.batteryPercent}% (~${rf.batteryMinutesRemaining}m)`}
        >
          <span className="flex items-end gap-[1px] h-2.5" aria-label={`RF ${rf.rfPercent}%`}>
            {[1, 2, 3, 4].map((lvl) => (
              <span
                key={lvl}
                style={{ height: `${lvl * 2 + 2}px` }}
                className={`w-[2px] ${
                  lvl <= bars
                    ? rfAlert
                      ? 'bg-status-rec'
                      : 'bg-status-ok'
                    : 'bg-border-hard'
                }`}
              />
            ))}
          </span>
          <span className={battAlert ? 'font-bold text-status-rec' : ''}>
            {rf.batteryPercent}%
          </span>
        </div>
      )}
    </div>
  );
}
