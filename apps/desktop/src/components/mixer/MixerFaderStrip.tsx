import { useEffect, useRef } from 'react';
import { subscribeMeterFrames } from '../../ipc/meterBus';
import type { TrackInfo } from '../../ipc/types';
import { useMonitorStore } from '../../stores/monitorStore';
import { useOutputMatrixStore } from '../../stores/outputMatrixStore';
import { useTracksStore } from '../../stores/tracksStore';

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
  const peakReadoutRef = useRef<HTMLSpanElement | null>(null);

  useEffect(() => {
    let last = 0;
    return subscribeMeterFrames((frame) => {
      const now = performance.now();
      if (now - last < 40) return;
      last = now;
      const db = frame.peaksDbfs[track.index] ?? -96;
      const pct = Math.max(0, Math.min(100, ((db + 60) / 60) * 100));
      if (meterFillRef.current) {
        meterFillRef.current.style.height = `${pct}%`;
        meterFillRef.current.style.backgroundColor =
          db >= -2 ? 'var(--color-rec)' : db >= -12 ? 'var(--color-warn)' : 'var(--color-ok)';
      }
      if (peakReadoutRef.current) {
        peakReadoutRef.current.textContent = db <= -80 ? '-∞' : `${db.toFixed(0)}`;
      }
    });
  }, [track.index]);

  const faderDb = send?.faderDb ?? 0;
  const pan = send?.pan ?? 0;
  const preFaderIso = send?.preFaderIso ?? true;
  const sendMix = send?.sendMix ?? true;
  const sendIfb1 = send?.sendIfb1 ?? false;
  const sendIfb2 = send?.sendIfb2 ?? false;

  const panLabel = pan <= -0.15 ? `L${Math.round(-pan * 100)}` : pan >= 0.15 ? `R${Math.round(pan * 100)}` : 'C';
  const stripeColor = track.customColor ?? (track.index < 2 ? '#EF4444' : DEFAULT_STRIPE);

  return (
    <div
      className="flex flex-col w-[96px] shrink-0 bg-bg-panel border border-border-hard select-none font-mono"
      style={{ borderTopWidth: '3px', borderTopColor: stripeColor }}
      aria-label={`Mixer Strip ${track.name}`}
    >
      {/* Header: BWF Channel Index + Name */}
      <div className="px-1.5 py-1 border-b border-border-hard/70 bg-bg-surface">
        <div className="flex items-center justify-between text-[9px] text-text-muted">
          <span>BWF {String(track.index + 1).padStart(2, '0')}</span>
          <span ref={peakReadoutRef} className="tabular-nums text-text-secondary">
            -∞
          </span>
        </div>
        <div
          className="text-[11px] font-bold text-text-primary truncate mt-0.5"
          title={track.name}
        >
          {track.name}
        </div>
      </div>

      {/* Input DSP & ISO Pre/Post */}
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
          onClick={() => void patchTrackSend({ index: track.index, preFaderIso: !preFaderIso })}
          className={`hw-key min-h-[22px] text-[9px] px-0.5 ${
            preFaderIso ? 'border-status-ok text-status-ok' : 'border-status-warn text-status-warn'
          }`}
          title="Toggle ISO Pre-Fader vs Post-Fader"
        >
          {preFaderIso ? 'PRE' : 'PST'}
        </button>
      </div>

      {/* Bus Sends: MIX / IFB1 / IFB2 */}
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

      {/* Pan Control */}
      <div className="px-1.5 py-1 border-b border-border-hard/50 flex flex-col gap-0.5">
        <div className="flex items-center justify-between text-[9px] text-text-muted">
          <span>PAN</span>
          <button
            type="button"
            onClick={() => void patchTrackSend({ index: track.index, pan: 0 })}
            className="text-text-primary hover:text-border-active tabular-nums"
            title="Click to center pan"
          >
            {panLabel}
          </button>
        </div>
        <input
          type="range"
          aria-label={`${track.name} Pan`}
          min={-1}
          max={1}
          step={0.05}
          value={pan}
          onChange={(e) =>
            void patchTrackSend({ index: track.index, pan: Number(e.target.value) })
          }
          className="w-full accent-status-accent h-1.5 cursor-pointer"
        />
      </div>

      {/* Vertical Fader + Live Meter Bar */}
      <div className="flex-1 min-h-[180px] flex items-center justify-center gap-2 px-2 py-2 bg-bg-inset/40">
        <div className="h-full flex items-center justify-center w-7">
          <input
            type="range"
            aria-label={`${track.name} Fader`}
            min={-60}
            max={12}
            step={0.5}
            value={faderDb}
            onDoubleClick={() => void patchTrackSend({ index: track.index, faderDb: 0 })}
            onChange={(e) =>
              void patchTrackSend({ index: track.index, faderDb: Number(e.target.value) })
            }
            className="w-[155px] -rotate-90 accent-border-active cursor-pointer"
          />
        </div>
        <div className="w-2.5 h-[155px] bg-bg-inset border border-border-hard/60 flex flex-col justify-end overflow-hidden">
          <div ref={meterFillRef} className="w-full transition-none" style={{ height: '0%' }} />
        </div>
      </div>

      {/* Fader dB readout */}
      <div className="text-center text-[10px] py-0.5 border-t border-border-hard/50 tabular-nums text-text-secondary">
        {faderDb <= -59.5 ? '-∞ dB' : `${faderDb > 0 ? '+' : ''}${faderDb.toFixed(1)} dB`}
      </div>

      {/* MUTE / SOLO / PFL */}
      <div className="grid grid-cols-3 gap-0.5 p-1 border-t border-border-hard/70">
        <button
          type="button"
          onClick={() => {
            toggleMute(track.index);
            void patchTrackSend({ index: track.index, mute: !track.mute });
          }}
          className={`hw-key min-h-[26px] text-[10px] font-bold ${
            track.mute ? 'bg-status-rec text-white border-status-rec' : 'text-text-secondary'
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
          onClick={() => togglePfl(track.index)}
          className={`hw-key min-h-[26px] text-[10px] font-bold ${
            track.pfl ? 'bg-status-accent text-bg-base border-status-accent' : 'text-text-secondary'
          }`}
        >
          PFL
        </button>
      </div>
    </div>
  );
}
