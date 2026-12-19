import { useEffect, useRef, useState } from 'react';
import { ContextMenu } from '../common/ContextMenu';
import { getLatestMeterFrame, subscribeMeterFrames } from '../../ipc/meterBus';
import type { RowDensity, TrackInfo } from '../../ipc/types';
import { useIntelligenceStore } from '../../stores/intelligenceStore';
import { useLayoutStore } from '../../stores/layoutStore';
import { useMonitorStore } from '../../stores/monitorStore';
import { useTracksStore } from '../../stores/tracksStore';
import { useTransportStore } from '../../stores/transportStore';
import { CanvasMeter } from './CanvasMeter';
import { RfOverlayBadge } from './RfOverlayBadge';

// Q81: Auto-colored by role (Mix amber, Boom green, Lavs cyan, Plant purple, LTC gray)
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
  compact: { row: 'py-0', btn: 'min-h-[22px] text-[9px]', input: 'min-h-[22px] text-[11px]' },
  normal: { row: 'py-0.5', btn: 'min-h-[28px] text-[10px]', input: 'min-h-[28px] text-xs' },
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
    toggleArm,
    toggleSolo,
    toggleMute,
    toggleStereoLink,
    setTrackName,
    setTrackColor,
    toggleHideTrack,
    cycleDuganMode,
  } = useTracksStore();

  const isNextSpeaker = useIntelligenceStore((s) => s.nextSpeakerTracks.includes(track.index));
  const isActiveSpeaker = useIntelligenceStore((s) => s.activeSpeakerTracks.includes(track.index));
  const accent = track.customColor ?? GROUP_COLORS[track.colorGroup] ?? '#666666';
  const dc = DENSITY_CLASSES[rowDensity];

  // Q77: Numeric peak dBFS readout throttled to ~4 Hz (250ms) without React re-renders
  const [menuPos, setMenuPos] = useState<{ x: number; y: number } | null>(null);
  const nameInputRef = useRef<HTMLInputElement | null>(null);
  const peakReadoutRef = useRef<HTMLSpanElement | null>(null);
  useEffect(() => {
    let lastUpdate = 0;
    const renderPeak = (db: number) => {
      if (!peakReadoutRef.current) return;
      if (db <= -58) {
        peakReadoutRef.current.textContent = '-∞';
        peakReadoutRef.current.style.color = '';
      } else {
        peakReadoutRef.current.textContent = db.toFixed(1);
        peakReadoutRef.current.style.color =
          db >= -3 ? 'var(--color-rec)' : db >= -12 ? 'var(--color-warn)' : '';
      }
    };
    renderPeak(getLatestMeterFrame().peaksDbfs[track.index] ?? -96);
    return subscribeMeterFrames((frame) => {
      const now = performance.now();
      if (now - lastUpdate < 250) return;
      lastUpdate = now;
      renderPeak(frame.peaksDbfs[track.index] ?? -96);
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

  return (
    <div
      onContextMenu={(e) => {
        e.preventDefault();
        setMenuPos({ x: e.clientX, y: e.clientY });
      }}
      className={`grid grid-cols-[8px_28px_46px_44px_42px_36px_144px_1fr_44px_86px_52px_42px] items-center gap-1 px-1.5 ${dc.row} border-b ${
        isActiveSpeaker
          ? 'border-status-ok bg-bg-raised'
          : isNextSpeaker
            ? 'border-status-accent bg-bg-panel'
            : 'border-border-soft'
      } ${track.armed ? 'bg-bg-panel' : 'bg-bg-base opacity-55'}`}
    >
      <button
        type="button"
        onClick={cycleSwatch}
        aria-label={`Track ${track.number} Color`}
        title="Q81: Click to cycle track color swatch"
        className="h-full min-h-[20px] w-full border-0 p-0 cursor-pointer"
        style={{ backgroundColor: accent }}
      />

      <span className="font-mono text-xs font-bold text-text-secondary tabular-nums text-center">
        {String(track.number).padStart(2, '0')}
      </span>

      <button
        type="button"
        disabled={isRecording || track.ltcChannel}
        onMouseDown={(e) => {
          if (isRecording || track.ltcChannel || e.shiftKey) return;
          onArmSwipeStart?.(track.index, !track.armed);
        }}
        onMouseEnter={() => onArmSwipeEnter?.(track.index)}
        onClick={(e) => {
          if (e.shiftKey) {
            toggleArm(track.index, isRecording, true);
          } else if (!onArmSwipeStart) {
            toggleArm(track.index, isRecording, false);
          }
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
          track.solo ? 'bg-status-warn text-text-inverse border-status-warn' : 'text-text-secondary'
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
        title="Q83: Stereo Link odd/even pair (couples Arm + Solo + Mute)"
      >
        {track.number % 2 === 1 ? (track.stereoLinkedNext ? '⛓' : 'LNK') : '·'}
      </button>

      <input
        ref={nameInputRef}
        type="text"
        value={track.name}
        data-track-name-index={track.index}
        onChange={(e) => setTrackName(track.index, e.target.value)}
        onKeyDown={handleNameKeyDown}
        aria-label={`Track ${track.number} Name`}
        className={`bg-bg-inset border border-border-soft focus:border-border-active focus:outline-none px-1.5 ${dc.input} font-mono text-text-primary`}
      />

      <CanvasMeter channelIndex={track.index} orientation="horizontal" armed={track.armed} />

      <span
        ref={peakReadoutRef}
        data-testid={`track-peak-${track.number}`}
        className="font-mono text-[10px] text-text-secondary tabular-nums text-right pr-0.5"
        title="Q77: Live peak dBFS (4 Hz)"
      >
        -∞
      </span>

      <RfOverlayBadge trackIndex={track.index} />

      <button
        type="button"
        disabled={track.ltcChannel}
        onClick={() => cycleDuganMode(track.index)}
        className={`hw-key ${dc.btn} font-mono ${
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
