import { useEffect, useRef, useState } from 'react';
import { getLatestMeterFrame, subscribeMeterFrames } from '../../ipc/meterBus';
import type { RowDensity, TrackInfo } from '../../ipc/types';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useLayoutStore } from '../../stores/layoutStore';
import { useMonitorStore } from '../../stores/monitorStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { ContextMenu } from '../common/ContextMenu';
import { CanvasMeter } from './CanvasMeter';
import { RfOverlayBadge } from './RfOverlayBadge';

const GROUP_COLORS: Record<string, string> = {
  mix: '#FFB000',
  boom: '#00C853',
  lav: '#00E5FF',
  plant: '#AA00FF',
  amb: '#00B0FF',
  playback: '#FF6D00',
  aux: '#888888',
  ltc: '#777777',
};

const SWATCH_CYCLE = ['#FFB000', '#00C853', '#00E5FF', '#AA00FF', '#FF6D00', '#777777'];

const DENSITY_CLASSES: Record<RowDensity, { row: string; btn: string; input: string }> = {
  compact: { row: 'py-0', btn: 'min-h-[22px] text-[9px]', input: 'min-h-[22px] text-xs' },
  normal: { row: 'py-0.5', btn: 'min-h-[28px] text-[10px]', input: 'min-h-[28px] text-[13px]' },
  large: { row: 'py-1.5', btn: 'min-h-[36px] text-[11px]', input: 'min-h-[36px] text-sm' },
};

interface TrackRowProps {
  track: TrackInfo;
  onArmSwipeStart?: (index: number, nextArmed: boolean) => void;
  onArmSwipeEnter?: (index: number) => void;
}

export function TrackRow({ track, onArmSwipeStart, onArmSwipeEnter }: TrackRowProps) {
  const isRecording = useTransportStore((s) => s.transport === 'recording');
  const soloMode = useMonitorStore((s) => s.soloMode);
  const rowDensity = useLayoutStore((s) => s.rowDensity);
  const {
    toggleArm, toggleSolo, toggleMute, toggleStereoLink, setTrackName,
    setTrackColor, toggleHideTrack, setTrackGain, cycleTrackHpf, toggleTrackPhase, cycleDuganMode,
  } = useTracksStore();

  const isNextSpeaker = useIntelligenceStore((s) => s.nextSpeakerTracks.includes(track.index));
  const isActiveSpeaker = useIntelligenceStore((s) => s.activeSpeakerTracks.includes(track.index));
  const accent = track.customColor ?? GROUP_COLORS[track.colorGroup] ?? '#666666';
  const dc = DENSITY_CLASSES[rowDensity];
  const [menuPos, setMenuPos] = useState<{ x: number; y: number } | null>(null);
  const nameInputRef = useRef<HTMLInputElement | null>(null);
  const peakReadoutRef = useRef<HTMLSpanElement | null>(null);
  const duganBarRef = useRef<HTMLSpanElement | null>(null);

  useEffect(() => {
    let lastUpdate = 0;
    const renderTelemetry = (db: number, grDb: number) => {
      if (peakReadoutRef.current) {
        if (db <= -58) {
          peakReadoutRef.current.textContent = '-∞';
          peakReadoutRef.current.style.color = '';
        } else {
          peakReadoutRef.current.textContent = db.toFixed(1);
          peakReadoutRef.current.style.color =
            db >= -3 ? 'var(--color-rec)' : db >= -12 ? 'var(--color-warn)' : '';
        }
      }
      if (duganBarRef.current) {
        const pct = Math.min(100, Math.round((Math.abs(grDb) / 18) * 100));
        duganBarRef.current.style.width = `${pct}%`;
      }
    };
    const latest = getLatestMeterFrame();
    renderTelemetry(latest.peaksDbfs[track.index] ?? -96, latest.duganGrDb[track.index] ?? 0);
    return subscribeMeterFrames((frame) => {
      const now = performance.now();
      if (now - lastUpdate < 250) return;
      lastUpdate = now;
      renderTelemetry(frame.peaksDbfs[track.index] ?? -96, frame.duganGrDb[track.index] ?? 0);
    });
  }, [track.index]);

  const cycleSwatch = () => {
    const idx = SWATCH_CYCLE.indexOf(accent);
    setTrackColor(track.index, SWATCH_CYCLE[(idx + 1) % SWATCH_CYCLE.length]);
  };

  const handleNameKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Enter' || (e.key === 'Tab' && !e.shiftKey)) {
      const next = document.querySelector<HTMLInputElement>(
        `input[data-track-name-index="${track.index + 1}"]`,
      );
      if (next) {
        e.preventDefault();
        next.focus();
        next.select();
      }
    }
  };

  const hpf = track.hpfHz ?? 0;

  return (
    <div
      onContextMenu={(e) => {
        e.preventDefault();
        setMenuPos({ x: e.clientX, y: e.clientY });
      }}
      className={`grid grid-cols-[6px_26px_44px_42px_40px_34px_156px_1fr_44px_82px_34px_26px_50px_48px] items-center gap-1 px-1.5 ${dc.row} border-b ${
        isActiveSpeaker
          ? 'border-border-soft bg-status-ok/5'
          : isNextSpeaker
            ? 'border-border-soft bg-status-accent/5'
            : 'border-border-soft'
      } ${track.armed ? 'bg-bg-panel' : 'bg-bg-base opacity-50'}`}
    >
      <button
        type="button"
        onClick={cycleSwatch}
        aria-label={`Track ${track.number} Color`}
        title="Q81: Click to cycle track color swatch"
        className="h-full min-h-[20px] w-full border-0 p-0 cursor-pointer"
        style={{ backgroundColor: accent }}
      />

      <span className="font-mono text-xs font-bold text-text-muted tabular-nums text-center">
        {String(track.number).padStart(2, '0')}
      </span>

      <button
        type="button"
        disabled={isRecording || track.ltcChannel}
        onMouseDown={(e) => {
          if (e.button !== 0 || isRecording || track.ltcChannel || e.shiftKey) return;
          onArmSwipeStart?.(track.index, !track.armed);
        }}
        onMouseEnter={(e) => {
          if (e.buttons & 1) onArmSwipeEnter?.(track.index);
        }}
        onClick={(e) => {
          // detail 0 = pressed with the keyboard: there was no mouse press before it.
          if (e.shiftKey) toggleArm(track.index, isRecording, true);
          else if (!onArmSwipeStart || e.detail === 0) toggleArm(track.index, isRecording, false);
        }}
        aria-label={`Arm Track ${track.number}`}
        className={`hw-key ${dc.btn} font-mono ${
          track.ltcChannel
            ? 'text-text-muted'
            : track.armed
              ? 'bg-status-rec text-white border-status-rec'
              : 'text-text-muted'
        }`}
        title="Q80: Click, Shift+Click range, or drag-swipe down ARM column"
      >
        {track.ltcChannel ? 'LTC' : 'ARM'}
      </button>

      <button
        type="button"
        onClick={(e) => toggleSolo(track.index, soloMode, e.shiftKey)}
        aria-label={`Solo Track ${track.number}`}
        className={`hw-key ${dc.btn} font-mono ${
          track.solo ? 'bg-status-warn text-text-inverse border-status-warn' : 'text-text-muted'
        }`}
      >
        SOLO
      </button>

      <button
        type="button"
        disabled={track.ltcChannel}
        onClick={() => toggleMute(track.index)}
        aria-label={`Mute Track ${track.number}`}
        className={`hw-key ${dc.btn} font-mono ${
          track.mute ? 'bg-status-accent text-text-inverse border-status-accent' : 'text-text-muted'
        }`}
      >
        MUTE
      </button>

      <button
        type="button"
        disabled={track.ltcChannel || track.number % 2 === 0}
        onClick={() => toggleStereoLink(track.index)}
        aria-label={`Stereo Link Track ${track.number}`}
        className={`hw-key ${dc.btn} font-mono ${
          track.stereoLinkedNext ? 'border-border-active text-border-active' : 'text-text-muted'
        }`}
        title="Q83: Stereo Link odd/even pair"
      >
        {track.number % 2 === 1 ? 'LNK' : '·'}
      </button>

      <input
        ref={nameInputRef}
        type="text"
        value={track.name}
        data-track-name-index={track.index}
        onChange={(e) => setTrackName(track.index, e.target.value)}
        onKeyDown={handleNameKeyDown}
        aria-label={`Track ${track.number} Name`}
        className={`bg-transparent border border-transparent hover:border-white/10 focus:bg-bg-inset focus:border-border-active focus:outline-none px-1.5 ${dc.input} font-mono font-semibold text-text-primary`}
      />

      <CanvasMeter channelIndex={track.index} orientation="horizontal" armed={track.armed} />

      <span
        ref={peakReadoutRef}
        data-testid={`track-peak-${track.number}`}
        className="font-mono text-[11px] font-semibold text-text-secondary tabular-nums text-right pr-0.5"
        title="Q77: Live peak dBFS (4 Hz)"
      >
        -∞
      </span>

      <RfOverlayBadge trackIndex={track.index} />

      <button
        type="button"
        disabled={track.ltcChannel}
        onClick={() => cycleTrackHpf(track.index)}
        aria-label={`HPF Track ${track.number}`}
        className={`hw-key ${dc.btn} font-mono ${
          hpf > 0 ? 'border-border-active text-border-active' : 'text-text-muted'
        }`}
        title="High-Pass Filter (OFF / 80Hz / 120Hz)"
      >
        {hpf > 0 ? `${hpf}` : 'HPF'}
      </button>

      <button
        type="button"
        disabled={track.ltcChannel}
        onClick={() => toggleTrackPhase(track.index)}
        aria-label={`Phase Track ${track.number}`}
        className={`hw-key ${dc.btn} font-mono ${
          track.phaseInvert ? 'border-status-warn text-status-warn' : 'text-text-muted'
        }`}
        title="Phase Polarity Invert (Ø)"
      >
        Ø
      </button>

      <button
        type="button"
        disabled={track.ltcChannel}
        onClick={() => cycleDuganMode(track.index)}
        className={`hw-key ${dc.btn} font-mono flex flex-col items-center justify-center px-1 ${
          track.duganMode === 'AUTO'
            ? 'border-status-ok text-status-ok'
            : track.duganMode === 'MANUAL'
              ? 'border-status-warn text-status-warn'
              : 'text-text-muted'
        }`}
        title="Dugan Automixer (AUTO / MANUAL / OFF) + live GR bar"
      >
        <span>{track.duganMode === 'AUTO' ? 'DUG:A' : track.duganMode === 'MANUAL' ? 'DUG:M' : 'OFF'}</span>
        <span className="w-full h-[2px] bg-bg-base overflow-hidden mt-0.5">
          <span ref={duganBarRef} className="block h-full bg-status-warn" style={{ width: '0%' }} />
        </span>
      </button>

      <button
        type="button"
        disabled={track.ltcChannel}
        onClick={(e) => setTrackGain(track.index, e.shiftKey ? 0 : track.gainDb + (e.altKey ? -1 : 1))}
        aria-label={`Trim Gain Track ${track.number}`}
        className={`hw-key ${dc.btn} font-mono tabular-nums px-1 ${
          track.gainDb !== 0 ? 'border-border-active text-text-primary' : 'text-text-secondary'
        }`}
        title="Interactive Trim Gain (-24..+24 dB): Click +1dB, Alt+Click -1dB, Shift+Click reset 0dB"
      >
        {track.gainDb >= 0 ? `+${track.gainDb}` : track.gainDb}dB
      </button>

      {menuPos && (
        <ContextMenu
          x={menuPos.x}
          y={menuPos.y}
          ariaLabel={`Track ${track.number} Context Menu`}
          onClose={() => setMenuPos(null)}
          items={[
            { label: 'Rename Track', onSelect: () => { nameInputRef.current?.focus(); nameInputRef.current?.select(); } },
            { label: 'Cycle Track Color', onSelect: cycleSwatch },
            { label: track.stereoLinkedNext ? 'Unlink Stereo Pair' : 'Link Stereo Pair', disabled: track.ltcChannel || track.number % 2 === 0, onSelect: () => toggleStereoLink(track.index) },
            { label: track.armed ? 'Disarm Track' : 'Arm Track', disabled: isRecording || track.ltcChannel, onSelect: () => toggleArm(track.index, isRecording) },
            { label: track.solo ? 'Clear Solo' : 'Solo Track', onSelect: () => toggleSolo(track.index, soloMode, false) },
            { label: 'Hide Track', onSelect: () => toggleHideTrack(track.index) },
          ]}
        />
      )}
    </div>
  );
}
