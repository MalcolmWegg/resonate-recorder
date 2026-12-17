import type { TrackInfo } from '../../ipc/types';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useMonitorStore } from '../../stores/monitorStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { CanvasMeter } from './CanvasMeter';
import { RfOverlayBadge } from './RfOverlayBadge';

const GROUP_COLORS: Record<string, string> = {
  mix: '#FF6D00',
  boom: '#00E5FF',
  lav: '#00C853',
  plant: '#FFB000',
  amb: '#00B0FF',
  playback: '#AA00FF',
  aux: '#888888',
  ltc: '#FF2A2A',
};

interface TrackRowProps {
  track: TrackInfo;
}

export function TrackRow({ track }: TrackRowProps) {
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const soloMode = useMonitorStore((s) => s.soloMode);
  const { toggleArm, toggleSolo, toggleMute, toggleStereoLink, setTrackName, cycleDuganMode } =
    useTracksStore();

  const isNextSpeaker = useIntelligenceStore((s) => s.nextSpeakerTracks.includes(track.index));
  const isActiveSpeaker = useIntelligenceStore((s) => s.activeSpeakerTracks.includes(track.index));
  const accent = GROUP_COLORS[track.colorGroup] ?? '#666666';

  return (
    <div
      className={`grid grid-cols-[6px_28px_46px_46px_44px_34px_144px_1fr_92px_54px_44px] items-center gap-1 px-1.5 py-0.5 border-b ${
        isActiveSpeaker
          ? 'border-status-ok bg-bg-raised'
          : isNextSpeaker
            ? 'border-status-accent bg-bg-panel'
            : 'border-border-soft'
      } ${track.armed ? 'bg-bg-panel' : 'bg-bg-base opacity-75'}`}
    >
      <div className="h-full min-h-[26px]" style={{ backgroundColor: accent }} />

      <span className="font-mono text-xs font-bold text-text-secondary tabular-nums text-center">
        {String(track.number).padStart(2, '0')}
      </span>

      <button
        type="button"
        disabled={isRecording || track.ltcChannel}
        onClick={() => toggleArm(track.index, isRecording)}
        aria-label={`Arm Track ${track.number}`}
        className={`hw-key min-h-[28px] text-[10px] font-mono ${
          track.ltcChannel
            ? 'text-text-muted'
            : track.armed
              ? 'bg-status-rec text-white border-status-rec'
              : 'text-text-muted'
        }`}
        title={
          track.ltcChannel
            ? 'LTC input channel excluded from recording'
            : isRecording
              ? 'Locked while recording'
              : 'Arm/Disarm track'
        }
      >
        {track.ltcChannel ? 'LTC' : 'REC'}
      </button>

      <button
        type="button"
        onClick={(e) => toggleSolo(track.index, soloMode, e.shiftKey)}
        aria-label={`Solo Track ${track.number}`}
        className={`hw-key min-h-[28px] text-[10px] font-mono ${
          track.solo
            ? 'bg-status-warn text-text-inverse border-status-warn'
            : 'text-text-secondary'
        }`}
        title="Solo (Exclusive default; Shift+Click for Additive)"
      >
        SOLO
      </button>

      <button
        type="button"
        disabled={track.ltcChannel}
        onClick={() => toggleMute(track.index)}
        aria-label={`Mute Track ${track.number}`}
        className={`hw-key min-h-[28px] text-[10px] font-mono ${
          track.mute ? 'border-status-info text-status-info bg-bg-inset' : 'text-text-muted'
        }`}
      >
        MUTE
      </button>

      <button
        type="button"
        onClick={() => toggleStereoLink(track.index)}
        className={`hw-key min-h-[28px] text-[9px] font-mono ${
          track.stereoLinkedNext ? 'border-border-active text-border-active' : 'text-text-muted'
        }`}
        title="Q12: Link adjacent stereo pair"
      >
        {track.stereoLinkedNext ? 'LNK' : track.role}
      </button>

      <input
        type="text"
        value={track.name}
        onChange={(e) => setTrackName(track.index, e.target.value)}
        aria-label={`Track ${track.number} Name`}
        className="w-full px-1.5 py-1 bg-bg-inset border border-border-soft focus:border-border-active focus:outline-none font-mono text-[11px] font-semibold uppercase text-text-primary truncate"
      />

      <CanvasMeter channelIndex={track.index} orientation="horizontal" armed={track.armed} />

      <RfOverlayBadge trackIndex={track.index} />

      <button
        type="button"
        onClick={() => cycleDuganMode(track.index)}
        className={`hw-key min-h-[26px] text-[9px] font-mono ${
          track.duganMode === 'AUTO'
            ? 'border-status-ok text-status-ok'
            : track.duganMode === 'MANUAL'
              ? 'border-status-warn text-status-warn'
              : 'text-text-muted'
        }`}
        title="Q46: Dugan Automixer mode (AUTO / MANUAL / OFF)"
      >
        {track.duganMode === 'AUTO' ? 'DUG:A' : track.duganMode === 'MANUAL' ? 'DUG:M' : 'OFF'}
      </button>

      <span className="font-mono text-[11px] text-text-secondary tabular-nums text-right">
        {track.gainDb >= 0 ? `+${track.gainDb}` : track.gainDb}dB
      </span>
    </div>
  );
}
