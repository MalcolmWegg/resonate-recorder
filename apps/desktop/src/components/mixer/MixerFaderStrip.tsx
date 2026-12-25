import { useEffect, useRef } from 'react';
import { broadcastScaleNorm, subscribeMeterFrames } from '../../ipc/meterBus';
import type { TrackInfo } from '../../ipc/types';
import { useMonitorStore } from '../../stores/monitorStore';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';
import { useTracksStore } from '../../stores/tracksStore';
import { ConsoleFader } from './ConsoleFader';

interface MixerFaderStripProps {
  track: TrackInfo;
}

const DEFAULT_STRIPE = '#3B82F6';

export function MixerFaderStrip({ track }: MixerFaderStripProps) {
  const { toggleMute, toggleSolo, togglePfl, cycleTrackHpf, toggleTrackPhase } = useTracksStore();
  const soloMode = useMonitorStore((s) => s.soloMode);
  const send = useOutputMatrixStore(
    (s) => s.matrix.trackSends.find((t) => t.index === track.index),
  );
  const patchTrackSend = useOutputMatrixStore((s) => s.patchTrackSend);

  const meterFillRef = useRef<HTMLDivElement | null>(null);
  const peakLineRef = useRef<HTMLDivElement | null>(null);
  const clipLedRef = useRef<HTMLSpanElement | null>(null);
  const peakReadoutRef = useRef<HTMLSpanElement | null>(null);

  useEffect(() => {
    let last = 0;
    return subscribeMeterFrames((frame) => {
      const now = performance.now();
      if (now - last < 33) return;
      last = now;
      const db = frame.peaksDbfs[track.index] ?? -96;
      const holdDb = frame.peakHoldDbfs[track.index] ?? db;
      const clipped = Boolean(frame.clipped[track.index]);
      const pct = broadcastScaleNorm(db) * 100;
      const holdPct = broadcastScaleNorm(holdDb) * 100;

      if (meterFillRef.current) {
        meterFillRef.current.style.height = `${pct}%`;
        meterFillRef.current.style.backgroundColor =
          db >= -2 ? 'var(--color-rec)' : db >= -12 ? 'var(--color-warn)' : 'var(--color-ok)';
      }
      if (peakLineRef.current) {
        peakLineRef.current.style.bottom = `${holdPct}%`;
        peakLineRef.current.style.opacity = holdDb > -58 ? '1' : '0';
      }
      if (clipLedRef.current) {
        clipLedRef.current.style.backgroundColor = clipped ? '#FF2A2A' : '#1E293B';
      }
      if (peakReadoutRef.current) {
        peakReadoutRef.current.textContent = db <= -72 ? '-∞' : `${db.toFixed(0)}`;
      }
    });
  }, [track.index]);

  const faderDb = send?.faderDb ?? 0;
  const pan = send?.pan ?? 0;
  const ifbPre = send?.ifbPre ?? false;
  const sendMix = send?.sendMix ?? true;
  const sendIfb1 = send?.sendIfb1 ?? false;
  const sendIfb2 = send?.sendIfb2 ?? false;

  const panLabel =
    pan <= -0.025 ? `L${Math.round(-pan * 100)}` : pan >= 0.025 ? `R${Math.round(pan * 100)}` : 'C';
  const stripeColor = track.customColor ?? (track.index < 2 ? '#EF4444' : DEFAULT_STRIPE);
  const duganActive = track.duganMode && track.duganMode !== 'OFF';

  return (
    <div
      className="flex flex-col w-[108px] shrink-0 bg-bg-panel border border-border-hard select-none font-mono"
      style={{ borderTopWidth: '3px', borderTopColor: stripeColor }}
      aria-label={`Mixer Strip ${track.name}`}
    >
      <div className="px-1.5 py-1 border-b border-border-hard/70 bg-bg-raised">
        <div className="flex items-center justify-between text-[9px] text-text-muted">
          <span className="flex items-center gap-1">
            <span>TRK {String(track.index + 1).padStart(2, '0')}</span>
            {track.armed && <span className="w-1.5 h-1.5 rounded-full bg-status-rec" title="Armed" />}
          </span>
          <span className="flex items-center gap-1">
            <span ref={peakReadoutRef} className="tabular-nums text-text-secondary">
              -∞
            </span>
            <span ref={clipLedRef} className="w-1.5 h-1.5 rounded-full bg-slate-800" title="Clip" />
          </span>
        </div>
        <div className="text-[11px] font-bold text-text-primary truncate mt-0.5" title={track.name}>
          {track.name}
        </div>
      </div>

      <div className="grid grid-cols-3 gap-0.5 p-1 border-b border-border-hard/50">
        <button
          type="button"
          onClick={() => cycleTrackHpf(track.index)}
          className={`hw-key min-h-[22px] text-[9px] px-0.5 ${
            (track.hpfHz ?? 0) > 0 ? 'border-status-accent text-status-accent' : 'text-text-muted'
          }`}
          title="High-Pass Filter"
        >
          {(track.hpfHz ?? 0) > 0 ? `${track.hpfHz}` : 'HPF'}
        </button>
        <button
          type="button"
          onClick={() => toggleTrackPhase(track.index)}
          className={`hw-key min-h-[22px] text-[9px] px-0.5 ${
            track.phaseInvert ? 'border-status-warn text-status-warn' : 'text-text-muted'
          }`}
          title="Phase Invert"
        >
          Ø
        </button>
        <button
          type="button"
          onClick={() => void patchTrackSend({ index: track.index, ifbPre: !ifbPre })}
          aria-label={`IFB feed of ${track.name} before the fader`}
          aria-pressed={ifbPre}
          className={`hw-key min-h-[44px] text-[10px] px-0.5 ${
            ifbPre ? 'border-status-warn text-status-warn' : 'text-text-secondary'
          }`}
          title="IFB 1 and IFB 2 get this track before (PRE) or after (PST) the fader. MUTE cuts both. The recording is always raw"
        >
          {ifbPre ? 'PRE' : 'PST'}
        </button>
      </div>

      <div className="grid grid-cols-3 gap-0.5 p-1 border-b border-border-hard/50">
        <button
          type="button"
          onClick={() => void patchTrackSend({ index: track.index, sendMix: !sendMix })}
          className={`hw-key min-h-[22px] text-[9px] px-0.5 ${
            sendMix ? 'bg-status-accent/20 border-status-accent text-status-accent' : 'text-text-muted'
          }`}
        >
          MIX
        </button>
        <button
          type="button"
          onClick={() => void patchTrackSend({ index: track.index, sendIfb1: !sendIfb1 })}
          className={`hw-key min-h-[22px] text-[9px] px-0.5 ${
            sendIfb1 ? 'bg-status-ok/20 border-status-ok text-status-ok' : 'text-text-muted'
          }`}
        >
          IFB1
        </button>
        <button
          type="button"
          onClick={() => void patchTrackSend({ index: track.index, sendIfb2: !sendIfb2 })}
          className={`hw-key min-h-[22px] text-[9px] px-0.5 ${
            sendIfb2 ? 'bg-status-warn/20 border-status-warn text-status-warn' : 'text-text-muted'
          }`}
        >
          IFB2
        </button>
      </div>

      <div className="px-1.5 py-1 border-b border-border-hard/50 flex flex-col gap-0.5">
        <div className="flex items-center justify-between text-[9px] text-text-muted">
          <span>{duganActive ? `DUG:${String(track.duganMode).toUpperCase()}` : 'PAN'}</span>
          <span className="text-text-primary font-bold tabular-nums">{panLabel}</span>
        </div>
        <input
          type="range"
          aria-label={`Pan ${track.name}`}
          min={-1}
          max={1}
          step={0.05}
          value={pan}
          onDoubleClick={() => void patchTrackSend({ index: track.index, pan: 0 })}
          onChange={(e) => void patchTrackSend({ index: track.index, pan: Number(e.target.value) })}
          className="w-full h-1.5 accent-status-accent cursor-pointer"
        />
      </div>

      <div className="flex-1 min-h-[195px] flex items-stretch justify-center gap-1.5 px-1.5 py-2 bg-bg-inset">
        <ConsoleFader
          valueDb={faderDb}
          onChange={(db) => void patchTrackSend({ index: track.index, faderDb: db })}
          ariaLabel={`Fader ${track.name}`}
          accent="cyan"
          showScale
        />

        <div className="relative w-3 h-full bg-bg-inset border border-border-hard/80 overflow-hidden">
          <div
            ref={meterFillRef}
            className="absolute bottom-0 left-0 right-0"
            style={{ height: '0%' }}
          />
          <div
            ref={peakLineRef}
            className="absolute left-0 right-0 h-[2px] bg-white pointer-events-none"
            style={{ bottom: '0%', opacity: 0 }}
          />
          <div
            style={{ bottom: `${broadcastScaleNorm(-20) * 100}%` }}
            className="absolute left-0 right-0 h-[1px] bg-white/45 pointer-events-none"
          />
        </div>
      </div>

      <div className="text-center text-[10px] font-bold tabular-nums py-0.5 bg-bg-raised border-t border-border-hard/70 text-text-primary">
        {faderDb <= -59.5 ? '-∞ dB' : `${faderDb > 0 ? '+' : ''}${faderDb.toFixed(1)} dB`}
      </div>

      <div className="grid grid-cols-3 gap-0.5 p-1 border-t border-border-hard/70">
        <button
          type="button"
          onClick={() => toggleMute(track.index)}
          className={`hw-key min-h-[26px] text-[10px] font-bold ${
            track.mute ? 'bg-status-accent text-text-inverse border-status-accent' : 'text-text-secondary'
          }`}
        >
          M
        </button>
        <button
          type="button"
          onClick={(e) => toggleSolo(track.index, soloMode, e.shiftKey)}
          className={`hw-key min-h-[26px] text-[10px] font-bold ${
            track.solo ? 'bg-status-warn text-bg-base border-status-warn' : 'text-text-secondary'
          }`}
        >
          S
        </button>
        <button
          type="button"
          onClick={(e) => togglePfl(track.index, soloMode, e.shiftKey)}
          className={`hw-key min-h-[26px] text-[10px] font-bold ${
            track.pfl ? 'bg-status-info text-text-inverse border-status-info' : 'text-text-secondary'
          }`}
        >
          PFL
        </button>
      </div>
    </div>
  );
}
